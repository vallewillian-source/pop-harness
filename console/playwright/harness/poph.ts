import { execFile, spawn, type ChildProcess } from "node:child_process";
import { randomBytes } from "node:crypto";
import {
    appendFileSync,
    closeSync,
    existsSync,
    mkdirSync,
    mkdtempSync,
    openSync,
    readFileSync,
    rmSync,
    statSync,
    writeFileSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { buildPophToml } from "./config";
import {
    assertNotLocalStackPath,
    assertTmpdirAllowed,
    probeLocalStackHealthz,
    snapshotLocalStack,
    writeIsolationReport,
    type HealthzProbe,
    type LocalStackSnapshot,
} from "./guards";
import { getFreePort } from "./ports";
import { vapidKeys } from "../stubs/push";

export interface HarnessOptions {
    binary: string;
    llmUrl: string;
    llmModel: string;
    evolutionUrl: string | null;
    jwksFile: string;
    issuer: string;
    audience: string;
    modelsDir: string | null;
    assistant: boolean;
    plugins: boolean;
    outDir: string;
    popAuth?: boolean;
    env?: Record<string, string>;
    transcriptionUrl?: string | null;
    firstRun?: boolean;
}

export interface Harness {
    baseUrl: string;
    globalToken: string;
    dataDir: string;
    logFile: string;
    stop(): Promise<void>;
}

const DEFAULT_LLM_KEY_ENV = "POPH_E2E_LLM_KEY";
const TRANSCRIPTION_KEY_ENV = "POPH_E2E_TRANSCRIPTION_KEY";
const HEALTH_POLL_MS = 250;
const HEALTH_CONFIRM_MS = 100;
const ATTEMPT_HEALTH_TIMEOUT_MS = 45_000;
const BOOT_ATTEMPTS = 3;
const STOP_SIGTERM_MS = 10_000;
const STOP_SIGKILL_MS = 10_000;
const COMMAND_TIMEOUT_MS = 120_000;
const LOG_TAIL_CHARS = 8000;
const ENV_NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;
const EXTRA_ENV_NAMES = new Set([
    "POPH_AUTO_CLOSE_ENABLED",
    "POPH_AUTO_CLOSE_INTERVAL_MINUTES",
    "POPH_AUTO_CLOSE_INACTIVITY_MINUTES",
    "POPH_AUTO_CLOSE_MAX_PER_CYCLE",
]);
const AUTO_CLOSE_ENV: Record<string, string> = {
    POPH_AUTO_CLOSE_ENABLED: "true",
    POPH_AUTO_CLOSE_INTERVAL_MINUTES: "1",
    POPH_AUTO_CLOSE_INACTIVITY_MINUTES: "1",
};
const MANAGED_ENV_NAMES = new Set([
    "PATH",
    "HOME",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "USER",
    "LOGNAME",
    "POPH_CIPHER_KEY",
    "EVOLUTION_API_KEY",
    "POPH_MEDIA_SIGNING_KEY",
    "POPH_MEDIA_S3_ACCESS_KEY",
    "POPH_MEDIA_S3_SECRET_KEY",
    "POPH_VAPID_PRIVATE_KEY",
    "POPH_VAPID_PUBLIC_KEY",
    "POPH_VAPID_SUBJECT",
    "POPH_CONFIG",
    "POPH_CLUSTER",
    "POPH_CLUSTER_SECRET",
    "POPH_DATA_DIRECTORY",
    "POPH_SERVER_ADDRESS",
    "POPH_SERVER_PORT",
    "POPH_LOG_LEVEL",
    "POPH_LOG_FORMAT",
    "POPH_E2E_LLM_KEY_ENV",
    "POPH_E2E_TRANSCRIPTION_KEY",
    "POPH_E2E_LLM_URL",
    "POPH_E2E_LLM_MODEL",
    "POPH_E2E_BINARY",
    "POPH_E2E_OUT",
    "POPH_E2E_KEEP",
    "POPH_E2E_MODELS_DIR",
    "POPH_E2E_BROWSER",
    "POPH_E2E_WORKERS",
    "POPH_E2E_INSTALL_MODEL",
    "POPH_E2E_NO_BUILD",
    "LLM_API_KEY",
    "ANTIGRAVITY_API_KEY",
    "TYPESAFE_API_KEY",
]);

export function harnessBinaryPath(): string {
    const value = (process.env.POPH_E2E_BINARY ?? "").trim();
    if (value === "") {
        throw new Error(
            "poph binary is missing: pass --binary <path> to scripts/console-e2e.sh or set POPH_E2E_BINARY",
        );
    }
    return resolve(value);
}

function disposableSecret(): string {
    return `e2e-${randomBytes(24).toString("hex")}`;
}

function inheritedValue(name: string): string | undefined {
    const value = process.env[name];
    if (value === undefined) {
        return undefined;
    }
    const trimmed = value.trim();
    return trimmed === "" ? undefined : trimmed;
}

function applyExtraEnv(target: Record<string, string>, extra: Record<string, string> | undefined): void {
    if (extra === undefined) {
        return;
    }
    for (const [name, value] of Object.entries(extra)) {
        if (!EXTRA_ENV_NAMES.has(name)) {
            throw new Error(`refusing harness environment variable: ${name}`);
        }
        if (value.includes("\u0000") || value.includes("\n")) {
            throw new Error(`invalid value for harness environment variable: ${name}`);
        }
        target[name] = value;
    }
}

function childEnvironment(llmKeyEnv: string, withLlmKey = true): Record<string, string> {
    const env: Record<string, string> = {};
    for (const name of ["PATH", "HOME", "TMPDIR", "LANG", "LC_ALL", "USER", "LOGNAME"]) {
        const value = inheritedValue(name);
        if (value !== undefined) {
            env[name] = value;
        }
    }
    const vapid = vapidKeys();
    env.POPH_CIPHER_KEY = disposableSecret();
    env.EVOLUTION_API_KEY = disposableSecret();
    env.POPH_MEDIA_SIGNING_KEY = disposableSecret();
    env.POPH_VAPID_PRIVATE_KEY = vapid.privateKey;
    env.POPH_VAPID_PUBLIC_KEY = vapid.publicKey;
    env.POPH_VAPID_SUBJECT = vapid.subject;
    if (withLlmKey) {
        env[llmKeyEnv] = disposableSecret();
    }
    env[TRANSCRIPTION_KEY_ENV] = disposableSecret();
    return env;
}

function llmKeyEnvName(): string {
    const raw = inheritedValue("POPH_E2E_LLM_KEY_ENV") ?? DEFAULT_LLM_KEY_ENV;
    if (!ENV_NAME.test(raw)) {
        throw new Error(`invalid llm key env name: ${raw}`);
    }
    if (MANAGED_ENV_NAMES.has(raw)) {
        throw new Error(
            `refusing llm key env name colliding with a managed variable: ${raw}`,
        );
    }
    if (raw.startsWith("POPH_") && raw !== DEFAULT_LLM_KEY_ENV) {
        throw new Error(`refusing llm key env name under the POPH_ prefix: ${raw}`);
    }
    return raw;
}

function assertExecutableBinary(binary: string): string {
    const resolved = resolve(binary);
    assertNotLocalStackPath(resolved, "binary");
    if (!existsSync(resolved)) {
        throw new Error(`poph binary not found: ${resolved}`);
    }
    const stat = statSync(resolved);
    if (!stat.isFile() || (stat.mode & 0o111) === 0) {
        throw new Error(`poph binary is not executable: ${resolved}`);
    }
    return resolved;
}

function resolvePluginProgram(binary: string, plugins: boolean): string | null {
    if (!plugins) {
        return null;
    }
    const dir = dirname(binary);
    for (const name of ["plugin-eco", "poph-plugin-eco"]) {
        const candidate = join(dir, name);
        if (existsSync(candidate)) {
            const stat = statSync(candidate);
            if (stat.isFile() && (stat.mode & 0o111) !== 0) {
                return candidate;
            }
        }
    }
    throw new Error(
        `integration plugins requested but no plugin-eco binary sits next to ${binary}`,
    );
}

interface CommandResult {
    stdout: string;
    stderr: string;
}

function runCommand(
    binary: string,
    args: string[],
    env: Record<string, string>,
    cwd: string,
): Promise<CommandResult> {
    return new Promise((resolvePromise, rejectPromise) => {
        execFile(
            binary,
            args,
            { env, cwd, timeout: COMMAND_TIMEOUT_MS, maxBuffer: 10 * 1024 * 1024 },
            (error, stdout, stderr) => {
                if (error) {
                    const tail = `${stdout}\n${stderr}`.trim().slice(-LOG_TAIL_CHARS);
                    rejectPromise(
                        new Error(
                            `command ${args.join(" ")} failed: ${tail === "" ? error.message : tail}`,
                        ),
                    );
                    return;
                }
                resolvePromise({ stdout, stderr });
            },
        );
    });
}

function logTail(logFile: string): string {
    try {
        return readFileSync(logFile, "utf8").slice(-LOG_TAIL_CHARS);
    } catch {
        return "(no harness log)";
    }
}

function delay(ms: number): Promise<void> {
    return new Promise((resolvePromise) => {
        setTimeout(resolvePromise, ms);
    });
}

async function probeHealthz(baseUrl: string): Promise<boolean> {
    try {
        const response = await fetch(`${baseUrl}/healthz`, {
            signal: AbortSignal.timeout(5000),
        });
        await response.text();
        return response.status === 200;
    } catch {
        return false;
    }
}

function killGroup(child: ChildProcess, signal: NodeJS.Signals): void {
    const pid = child.pid;
    if (pid === undefined) {
        return;
    }
    try {
        process.kill(-pid, signal);
        return;
    } catch {
        try {
            child.kill(signal);
        } catch {
            return;
        }
    }
}

function waitForExit(child: ChildProcess, timeoutMs: number): Promise<boolean> {
    if (child.exitCode !== null || child.signalCode !== null) {
        return Promise.resolve(true);
    }
    return new Promise<boolean>((resolvePromise) => {
        const timer = setTimeout(() => {
            child.off("exit", onExit);
            resolvePromise(false);
        }, timeoutMs);
        function onExit(): void {
            clearTimeout(timer);
            resolvePromise(true);
        }
        child.once("exit", onExit);
    });
}

function childExited(child: ChildProcess): boolean {
    return child.exitCode !== null || child.signalCode !== null;
}

export async function startHarness(options: HarnessOptions): Promise<Harness> {
    const binary = assertExecutableBinary(options.binary);
    const outDir = resolve(options.outDir);
    assertNotLocalStackPath(outDir, "output directory");
    const jwksFile = resolve(options.jwksFile);
    assertNotLocalStackPath(jwksFile, "jwks file");
    if (!existsSync(jwksFile)) {
        throw new Error(`jwks file not found: ${jwksFile}`);
    }
    const pluginProgram = resolvePluginProgram(binary, options.plugins);
    const keyEnv = llmKeyEnvName();
    const firstRun = options.firstRun === true;
    const tmpRoot = assertTmpdirAllowed();
    const env = childEnvironment(keyEnv, !firstRun);
    applyExtraEnv(env, options.env);
    if (inheritedValue("POPH_E2E_AUTO_CLOSE") === "1") {
        for (const [name, value] of Object.entries(AUTO_CLOSE_ENV)) {
            if (env[name] === undefined) {
                env[name] = value;
            }
        }
    }
    let port = await getFreePort();
    let baseUrl = `http://127.0.0.1:${port}`;
    const instanceRoot = mkdtempSync(join(tmpRoot, "poph-e2e-"));
    const dataDir = join(instanceRoot, "data");
    const configPath = join(instanceRoot, "poph.toml");
    let logFile = join(outDir, "harness", `poph-${port}.log`);
    let child: ChildProcess | null = null;
    let stopped = false;
    let stopPromise: Promise<void> | null = null;
    let before: LocalStackSnapshot | null = null;
    let healthBefore: HealthzProbe | null = null;

    async function recordIsolation(): Promise<void> {
        const [after, healthAfter] = await Promise.all([
            snapshotLocalStack(),
            probeLocalStackHealthz(),
        ]);
        writeIsolationReport(
            outDir,
            before ?? after,
            after,
            healthBefore ?? healthAfter,
            healthAfter,
        );
    }

    async function cleanupInstance(): Promise<void> {
        if (process.env.POPH_E2E_KEEP === "1") {
            return;
        }
        rmSync(instanceRoot, { recursive: true, force: true });
    }

    async function stopChild(): Promise<void> {
        if (child === null) {
            return;
        }
        const current = child;
        if (childExited(current)) {
            return;
        }
        killGroup(current, "SIGTERM");
        if (!(await waitForExit(current, STOP_SIGTERM_MS))) {
            killGroup(current, "SIGKILL");
            await waitForExit(current, STOP_SIGKILL_MS);
        }
    }

    const stop = (): Promise<void> => {
        if (stopPromise !== null) {
            return stopPromise;
        }
        stopPromise = (async () => {
            if (stopped) {
                return;
            }
            stopped = true;
            try {
                await stopChild();
                await recordIsolation().catch(() => undefined);
            } finally {
                await cleanupInstance();
            }
        })();
        return stopPromise;
    };

    function writeToml(globalHash: string, assistantInstructionsFile: string | null): void {
        const toml = buildPophToml({
            port,
            baseUrl,
            dataDir,
            modelsDir: options.modelsDir === null ? null : resolve(options.modelsDir),
            llmUrl: options.llmUrl,
            llmModel: options.llmModel,
            llmKeyEnv: keyEnv,
            evolutionUrl: options.evolutionUrl,
            jwksFile,
            issuer: options.issuer,
            audience: options.audience,
            globalToken: { label: "e2e", hash: globalHash },
            assistant: options.assistant,
            assistantInstructionsFile,
            pluginProgram,
            popAuth: options.popAuth === true,
            transcriptionUrl: options.transcriptionUrl ?? null,
            withoutModel: firstRun,
        });
        writeFileSync(configPath, toml, { mode: 0o600 });
    }

    async function waitHealthy(
        current: ChildProcess,
        spawnFailure: { error: Error | null },
        attemptLogFile: string,
    ): Promise<void> {
        const deadline = Date.now() + ATTEMPT_HEALTH_TIMEOUT_MS;
        while (Date.now() < deadline) {
            if (spawnFailure.error !== null) {
                throw spawnFailure.error;
            }
            if (childExited(current)) {
                throw new Error(
                    `poph exited early with code ${current.exitCode ?? current.signalCode}; log tail: ${logTail(attemptLogFile)}`,
                );
            }
            if (await probeHealthz(baseUrl)) {
                if (spawnFailure.error !== null) {
                    throw spawnFailure.error;
                }
                if (childExited(current)) {
                    throw new Error(
                        `poph exited before confirming health; log tail: ${logTail(attemptLogFile)}`,
                    );
                }
                await delay(HEALTH_CONFIRM_MS);
                if (spawnFailure.error !== null) {
                    throw spawnFailure.error;
                }
                if (childExited(current)) {
                    throw new Error(
                        `poph exited before confirming health; log tail: ${logTail(attemptLogFile)}`,
                    );
                }
                if (await probeHealthz(baseUrl)) {
                    return;
                }
            }
            await delay(HEALTH_POLL_MS);
        }
        throw new Error(`poph did not become healthy; log tail: ${logTail(attemptLogFile)}`);
    }

    try {
        [before, healthBefore] = await Promise.all([
            snapshotLocalStack(),
            probeLocalStackHealthz(),
        ]);
        mkdirSync(dataDir, { recursive: true });
        mkdirSync(dirname(logFile), { recursive: true });
        const tokenResult = await runCommand(
            binary,
            ["token", "global", "--label", "e2e", "--json"],
            env,
            instanceRoot,
        );
        let issued: Record<string, unknown>;
        try {
            issued = JSON.parse(tokenResult.stdout) as Record<string, unknown>;
        } catch {
            throw new Error("global token command did not answer JSON");
        }
        const globalToken = issued["valor_do_token"];
        const globalHash = issued.hash;
        if (typeof globalToken !== "string" || globalToken === "") {
            throw new Error("global token command answered without valor_do_token");
        }
        if (typeof globalHash !== "string" || globalHash === "") {
            throw new Error("global token command answered without hash");
        }
        const assistantInstructionsFile = options.assistant
            ? join(instanceRoot, "assistant-instructions.md")
            : null;
        if (assistantInstructionsFile !== null) {
            writeFileSync(
                assistantInstructionsFile,
                "# Console assistant\n\nFollow the instructions of the current test.\n",
                { mode: 0o600 },
            );
        }
        writeToml(globalHash, assistantInstructionsFile);
        const migrateResult = await runCommand(
            binary,
            ["--config", configPath, "migrate"],
            env,
            instanceRoot,
        );
        appendFileSync(logFile, migrateResult.stdout);
        appendFileSync(logFile, migrateResult.stderr);
        let lastError: unknown = null;
        for (let attempt = 0; attempt < BOOT_ATTEMPTS; attempt += 1) {
            if (attempt > 0) {
                port = await getFreePort();
                baseUrl = `http://127.0.0.1:${port}`;
                logFile = join(outDir, "harness", `poph-${port}.log`);
                mkdirSync(dirname(logFile), { recursive: true });
                writeToml(globalHash, assistantInstructionsFile);
            }
            const spawnFailure: { error: Error | null } = { error: null };
            const logFd = openSync(logFile, "a");
            try {
                child = spawn(
                    binary,
                    firstRun
                        ? ["--config", configPath, "serve", "--managed"]
                        : ["--config", configPath, "serve"],
                    {
                        env,
                        cwd: instanceRoot,
                        detached: true,
                        stdio: ["ignore", logFd, logFd],
                    },
                );
            } finally {
                closeSync(logFd);
            }
            child.once("error", (error: Error) => {
                if (spawnFailure.error === null) {
                    spawnFailure.error = error;
                }
            });
            try {
                await waitHealthy(child, spawnFailure, logFile);
                return { baseUrl, globalToken, dataDir, logFile, stop };
            } catch (error) {
                lastError = error;
                await stopChild();
            }
        }
        throw lastError instanceof Error
            ? lastError
            : new Error(`poph did not start after ${BOOT_ATTEMPTS} attempts`);
    } catch (error) {
        await stopChild();
        await recordIsolation().catch(() => undefined);
        await cleanupInstance().catch(() => undefined);
        throw error;
    }
}
