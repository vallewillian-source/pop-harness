import { spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { buildChildEnv } from "./child-env.js";
import { buildServerPaths } from "./paths.js";
import { isAllowedPort, isPortFree } from "./port.js";
import { provisionLocalServer } from "./provisioner.js";
import { loadSecrets, redactSecrets } from "./secrets.js";
import { PROVISION_STEP_IDS } from "./types.js";

const pophBinary = (process.env["POPH_BINARY"] ?? "").trim();

const describeIntegration = process.platform === "linux" && pophBinary !== "" ? describe : describe.skip;

function delay(ms: number): Promise<void> {
    return new Promise((resolvePromise) => {
        setTimeout(resolvePromise, ms);
    });
}

function collectOutput(child: ChildProcess): { read: () => string } {
    let buffer = "";
    const append = (chunk: Buffer | string): void => {
        if (buffer.length < 64_000) {
            buffer += chunk.toString();
        }
    };
    child.stdout?.on("data", append);
    child.stderr?.on("data", append);
    return { read: () => buffer };
}

async function waitForPortFree(port: number, timeoutMs: number): Promise<boolean> {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        if (await isPortFree(port)) {
            return true;
        }
        await delay(100);
    }
    return isPortFree(port);
}

describeIntegration("real poph provisioning", () => {
    it(
        "provisions a temporary server with the real poph and reaches /healthz",
        async () => {
            expect(existsSync(pophBinary)).toBe(true);
            const root = mkdtempSync(join(tmpdir(), "poph-dsi04a-integration-"));
            const home = join(root, "home");
            const temporary = join(root, "tmp");
            mkdirSync(home, { recursive: true, mode: 0o700 });
            mkdirSync(temporary, { recursive: true, mode: 0o700 });
            const parentEnv = {
                PATH: process.env["PATH"] ?? "/usr/bin:/bin",
                HOME: home,
                TMPDIR: temporary,
                LANG: "C.UTF-8",
            };
            const paths = buildServerPaths(join(root, "server"), "linux");
            let child: ChildProcess | null = null;
            let output = { read: () => "" };
            try {
                const result = await provisionLocalServer({
                    paths,
                    pophBinary,
                    platform: "linux",
                    parentEnv,
                    safeStorage: null,
                    skipModel: true,
                    organization: { name: "Integration Org", slug: "integration-org" },
                    llm: null,
                    defaultLocale: "en-US",
                });
                expect(result.ok).toBe(true);
                expect(result.error).toBeNull();
                expect(result.state.completedSteps).toEqual([...PROVISION_STEP_IDS]);
                expect(result.secretsBackend).toBe("file_0600");
                expect(result.fallbackNotice).toBe(true);
                const port = result.state.port;
                expect(port).not.toBeNull();
                if (port === null) {
                    return;
                }
                expect(isAllowedPort(port)).toBe(true);
                expect(port).toBeGreaterThanOrEqual(7480);
                expect(port).toBeLessThanOrEqual(7499);
                expect(result.state.version).not.toBeNull();

                const loaded = loadSecrets(paths.secretsPath, { safeStorage: null });
                expect(loaded.ok).toBe(true);
                if (!loaded.ok) {
                    return;
                }
                const record = loaded.record;
                expect(Buffer.from(record.cipherKey, "base64")).toHaveLength(32);
                expect(record.adminToken).not.toBeNull();
                expect((record.adminToken ?? "").length).toBeGreaterThan(10);
                const secrets = [record.cipherKey, record.adminToken ?? "", record.llmKey ?? ""].filter(
                    (value) => value !== "",
                );
                expect(statSync(paths.secretsPath).mode & 0o777).toBe(0o600);
                expect(statSync(paths.configPath).mode & 0o777).toBe(0o600);
                expect(statSync(paths.statePath).mode & 0o777).toBe(0o600);
                const configText = readFileSync(paths.configPath, "utf8");
                expect(configText).toContain("[admin]");
                expect(configText).toContain('label = "desktop"');
                expect(configText).toContain("hash = ");
                const stateText = readFileSync(paths.statePath, "utf8");
                for (const value of secrets) {
                    expect(configText).not.toContain(value);
                    expect(stateText).not.toContain(value);
                }

                const childEnv = buildChildEnv({
                    parentEnv,
                    platform: "linux",
                    secrets: { cipherKey: record.cipherKey },
                });
                child = spawn(pophBinary, ["--config", paths.configPath, "serve", "--stop-on-stdin-eof"], {
                    cwd: paths.serverDir,
                    env: childEnv,
                    stdio: ["pipe", "pipe", "pipe"],
                    windowsHide: true,
                });
                output = collectOutput(child);
                const exitPromise = new Promise<{ code: number | null; signal: NodeJS.Signals | null }>(
                    (resolvePromise) => {
                        child?.once("exit", (code, signal) => resolvePromise({ code, signal }));
                        child?.once("error", () => resolvePromise({ code: null, signal: null }));
                    },
                );
                let healthy = false;
                let lastError = "no response";
                const deadline = Date.now() + 25_000;
                while (Date.now() < deadline && !healthy) {
                    if (child.exitCode !== null) {
                        break;
                    }
                    try {
                        const response = await fetch(`http://127.0.0.1:${port}/healthz`, {
                            signal: AbortSignal.timeout(1000),
                        });
                        await response.text();
                        if (response.status === 200) {
                            healthy = true;
                            break;
                        }
                        lastError = `healthz status ${response.status}`;
                    } catch (error) {
                        lastError = error instanceof Error ? error.message : String(error);
                    }
                    await delay(150);
                }
                if (!healthy) {
                    const safeOutput = redactSecrets(output.read(), secrets);
                    throw new Error(`server did not become healthy: ${lastError}; output: ${safeOutput}`);
                }
                expect(healthy).toBe(true);
                child.stdin?.end();
                const exited = await Promise.race([
                    exitPromise,
                    delay(10_000).then(() => null),
                ]);
                expect(exited).not.toBeNull();
                if (exited !== null) {
                    expect(exited.code).toBe(0);
                }
                await expect(waitForPortFree(port, 3_000)).resolves.toBe(true);
            } finally {
                if (child !== null && child.exitCode === null && child.signalCode === null) {
                    try {
                        child.kill("SIGTERM");
                    } catch {
                        void 0;
                    }
                    await delay(500);
                    if (child.exitCode === null && child.signalCode === null) {
                        try {
                            child.kill("SIGKILL");
                        } catch {
                            void 0;
                        }
                    }
                }
                rmSync(root, { recursive: true, force: true });
            }
        },
        90_000,
    );
});
