import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { closeSync, existsSync, mkdirSync, openSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { modelCacheDir, modelReady } from "../../console/playwright/harness/model";
import { startHarness, type Harness } from "../../console/playwright/harness/poph";
import { getFreePort } from "../../console/playwright/harness/ports";
import { startEvolutionSink, type EvolutionSink } from "../../console/playwright/stubs/evolution";
import { createIdentity, type Identity } from "../../console/playwright/stubs/identity";
import { startLlmStub, type LlmStub } from "../../console/playwright/stubs/llm";
import { startPushSink, type PushSink } from "../../console/playwright/stubs/push";
import { startTranscriptionStub, type TranscriptionStub } from "../../console/playwright/stubs/transcription";
import {
    e2eOutDir,
    runJsonPath,
    sha256File,
    startEvolutionProxy,
    startRuntimeBridge,
    writeRunJson,
    type BridgeServer,
    type ProxyServer,
} from "../../console/playwright/fixtures/bridge";

type StopHolder = {
    __pophMobileE2eStop?: () => Promise<void>;
    __pophE2eStop?: () => Promise<void>;
};

function mobileRoot(): string {
    return resolve(dirname(fileURLToPath(import.meta.url)), "..");
}

function repoRoot(): string {
    return resolve(mobileRoot(), "..");
}

function gitHeadSha(): string {
    const result = spawnSync("git", ["-C", repoRoot(), "rev-parse", "HEAD"], { encoding: "utf8" });
    const sha = (result.stdout ?? "").trim();
    return sha === "" ? "unknown" : sha;
}

function delay(ms: number): Promise<void> {
    return new Promise((resolvePromise) => {
        setTimeout(resolvePromise, ms);
    });
}

function readLogTail(logFile: string): string {
    try {
        return readFileSync(logFile, "utf8").slice(-8000);
    } catch {
        return "(no mobile web server log)";
    }
}

async function waitForWebServer(
    child: ChildProcess,
    baseUrl: string,
    logFile: string,
): Promise<void> {
    const deadline = Date.now() + 30_000;
    while (Date.now() < deadline) {
        if (child.exitCode !== null || child.signalCode !== null) {
            throw new Error(
                `mobile web server exited early with code ${child.exitCode ?? child.signalCode}; log tail: ${readLogTail(logFile)}`,
            );
        }
        try {
            const response = await fetch(`${baseUrl}/`, {
                signal: AbortSignal.timeout(5000),
            });
            await response.text();
            if (response.status === 200) {
                return;
            }
        } catch {
            await delay(250);
        }
    }
    throw new Error(`mobile web server did not become healthy; log tail: ${readLogTail(logFile)}`);
}

async function stopChild(child: ChildProcess): Promise<void> {
    if (child.exitCode !== null || child.signalCode !== null) {
        return;
    }
    const exited = new Promise<void>((resolvePromise) => {
        child.once("exit", () => resolvePromise());
    });
    child.kill("SIGTERM");
    const graceful = await Promise.race([
        exited.then(() => true),
        delay(10_000).then(() => false),
    ]);
    if (!graceful) {
        child.kill("SIGKILL");
        await Promise.race([exited, delay(10_000)]);
    }
}

export default async function globalSetup(): Promise<() => Promise<void>> {
    const outDir = e2eOutDir();
    const startedAt = new Date().toISOString();
    const rawBinary = (process.env.POPH_E2E_BINARY ?? "").trim();
    if (rawBinary === "") {
        writeRunJson(outDir, {
            booted: false,
            reason: "POPH_E2E_BINARY is not set",
            outDir,
            startedAt,
        });
        return async () => undefined;
    }
    const binary = resolve(rawBinary);
    const distRaw = (process.env.POPH_MOBILE_DIST ?? "").trim();
    const dist = distRaw === "" ? join(mobileRoot(), "dist") : resolve(distRaw);
    if (!existsSync(join(dist, "index.html"))) {
        writeRunJson(outDir, {
            booted: false,
            reason: `mobile web export is missing at ${dist}; build it with pnpm --dir mobile exec expo export --platform web --output-dir ${dist} or run mobile/scripts/e2e.sh`,
            outDir,
            startedAt,
        });
        return async () => undefined;
    }
    let llm: LlmStub | undefined;
    let sink: EvolutionSink | undefined;
    let identity: Identity | undefined;
    let push: PushSink | undefined;
    let transcription: TranscriptionStub | undefined;
    let proxy: ProxyServer | undefined;
    let bridge: BridgeServer | undefined;
    let harness: Harness | undefined;
    let webChild: ChildProcess | undefined;
    let stopPromise: Promise<void> | null = null;

    const stopAll = (): Promise<void> => {
        if (stopPromise !== null) {
            return stopPromise;
        }
        stopPromise = (async () => {
            if (webChild !== undefined) {
                await stopChild(webChild).catch(() => undefined);
            }
            if (harness !== undefined) {
                await harness.stop().catch(() => undefined);
            }
            if (bridge !== undefined) {
                await bridge.stop().catch(() => undefined);
            }
            if (proxy !== undefined) {
                await proxy.stop().catch(() => undefined);
            }
            if (sink !== undefined) {
                await sink.stop().catch(() => undefined);
            }
            if (push !== undefined) {
                await push.stop().catch(() => undefined);
            }
            if (transcription !== undefined) {
                await transcription.stop().catch(() => undefined);
            }
            if (llm !== undefined) {
                await llm.stop().catch(() => undefined);
            }
        })();
        return stopPromise;
    };

    try {
        llm = await startLlmStub();
        sink = await startEvolutionSink();
        identity = await createIdentity();
        push = await startPushSink();
        transcription = await startTranscriptionStub();
        proxy = await startEvolutionProxy(sink.url, sink.apiKey);
        bridge = await startRuntimeBridge({ sink, identity, onShutdown: stopAll });
        const modelsDir = modelCacheDir();
        const plugins = existsSync(join(dirname(binary), "poph-plugin-eco"));
        harness = await startHarness({
            binary,
            llmUrl: llm.url,
            llmModel: llm.model,
            evolutionUrl: proxy.url,
            jwksFile: identity.jwksFile,
            issuer: identity.issuer,
            audience: identity.audience,
            modelsDir: modelReady(modelsDir) ? modelsDir : null,
            transcriptionUrl: transcription.url,
            assistant: true,
            plugins,
            popAuth: true,
            outDir,
        });
        const port = await getFreePort();
        const mobileBaseUrl = `http://127.0.0.1:${port}`;
        mkdirSync(outDir, { recursive: true });
        const logFile = join(outDir, "mobile-serve-web.log");
        const logFd = openSync(logFile, "a", 0o600);
        const serveScript = join(mobileRoot(), "scripts", "serve-web.mjs");
        try {
            webChild = spawn(
                process.execPath,
                [
                    serveScript,
                    "--dist",
                    dist,
                    "--target",
                    harness.baseUrl,
                    "--host",
                    "127.0.0.1",
                    "--port",
                    String(port),
                ],
                { cwd: mobileRoot(), stdio: ["ignore", logFd, logFd] },
            );
        } finally {
            closeSync(logFd);
        }
        await waitForWebServer(webChild, mobileBaseUrl, logFile);
        let binarySha256 = "unknown";
        try {
            binarySha256 = sha256File(binary);
        } catch {
            binarySha256 = "unknown";
        }
        writeRunJson(outDir, {
            booted: true,
            baseUrl: harness.baseUrl,
            globalToken: harness.globalToken,
            dataDir: harness.dataDir,
            logFile: harness.logFile,
            binary,
            binarySha256,
            harnessSha: gitHeadSha(),
            outDir,
            startedAt,
            llm: {
                url: llm.url,
                model: llm.model,
                keyEnv: llm.keyEnv,
                external: (process.env.POPH_E2E_LLM_URL ?? "").trim() !== "",
            },
            sink: { url: sink.url, apiKey: sink.apiKey, proxyUrl: proxy.url },
            identity: {
                issuer: identity.issuer,
                audience: identity.audience,
                jwksFile: identity.jwksFile,
            },
            push: { url: push.url },
            transcription: { url: transcription.url, model: transcription.model, keyEnv: transcription.keyEnv },
            bridgeUrl: bridge.url,
        });
        const runPath = runJsonPath(outDir);
        const raw = JSON.parse(readFileSync(runPath, "utf8")) as Record<string, unknown>;
        raw["mobileBaseUrl"] = mobileBaseUrl;
        raw["mobileDist"] = dist;
        raw["mobilePort"] = port;
        if (typeof webChild.pid === "number") {
            raw["mobilePid"] = webChild.pid;
        }
        writeFileSync(runPath, `${JSON.stringify(raw, null, 2)}\n`, { mode: 0o600 });
        process.env.POPH_MOBILE_BASE_URL = mobileBaseUrl;
        (globalThis as StopHolder).__pophMobileE2eStop = stopAll;
        (globalThis as StopHolder).__pophE2eStop = stopAll;
        return stopAll;
    } catch (error) {
        await stopAll();
        throw error;
    }
}
