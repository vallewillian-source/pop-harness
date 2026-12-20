import { spawn, type ChildProcess } from "node:child_process";
import { mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { dirname } from "node:path";
import { StringDecoder } from "node:string_decoder";
import {
    createServerLog,
    DEFAULT_LOG_MAX_BYTES,
    DEFAULT_LOG_MAX_FILES,
    DEFAULT_RECENT_LOG_LINES,
    type ServerLog,
} from "./log-file.js";
import { buildServerPaths } from "./paths.js";
import {
    PROVISION_STEP_IDS,
    type LocalServerEnv,
    type LocalServerState,
    type LocalServerStatus,
    type ProvisionStepId,
} from "./types.js";

export const HEALTH_CHECK_TIMEOUT_MS = 25_000;
export const HEALTH_POLL_INTERVAL_MS = 150;
export const HEALTH_REQUEST_TIMEOUT_MS = 1_000;
export const VERSION_CHECK_TIMEOUT_MS = 5_000;
export const STOP_STDIN_TIMEOUT_MS = 10_000;
export const STOP_KILL_TIMEOUT_MS = 2_000;
export const STOP_QUIT_TIMEOUT_MS = 12_000;
export const CRASH_BACKOFF_MS = [1_000, 2_000, 5_000, 10_000, 30_000] as const;
export const CRASH_WINDOW_MS = 5 * 60 * 1_000;
export const MAX_CRASHES = 5;
export const RECENT_LOG_LINES = DEFAULT_RECENT_LOG_LINES;

export type SupervisorErrorCode =
    | "port_in_use"
    | "health_timeout"
    | "crash_loop"
    | "spawn_failed"
    | "server_exited";

export type SupervisorState = LocalServerState & {
    errorCode: SupervisorErrorCode | null;
    recentLog: string[];
};

export type SupervisorStateListener = (state: SupervisorState) => void;

export type FetchResponseLike = {
    status: number;
    text(): Promise<string>;
};

export type FetchLike = (
    input: string,
    init?: { method?: string; headers?: Record<string, string>; signal?: AbortSignal },
) => Promise<FetchResponseLike>;

export type SupervisorOptions = {
    binaryPath: string;
    configPath: string;
    serverDir: string;
    port: number;
    env: () => LocalServerEnv;
    platform?: NodeJS.Platform;
    fetch?: FetchLike;
    healthTimeoutMs?: number;
    healthPollMs?: number;
    healthRequestTimeoutMs?: number;
    versionTimeoutMs?: number;
    stopTimeoutMs?: number;
    killTimeoutMs?: number;
    quitTimeoutMs?: number;
    backoffMs?: readonly number[];
    crashWindowMs?: number;
    maxCrashes?: number;
    recentLines?: number;
    logMaxBytes?: number;
    logMaxFiles?: number;
    statePath?: string;
    logPath?: string;
    now?: () => number;
    onStateChange?: SupervisorStateListener;
};

type AttemptOutcome = "running" | "restarting" | "failed" | "stopped";

type Attempt = {
    token: number;
    abort: AbortController;
    settled: boolean;
    exited: boolean;
    closingForFailure: boolean;
    spawnError: Error | null;
    child: ChildProcess | null;
    exit: ExitWaiter | null;
    outputLines: string[];
    resolve: (outcome: AttemptOutcome) => void;
};

type ExitWaiter = {
    promise: Promise<void>;
    resolve: () => void;
};

function createExitWaiter(): ExitWaiter {
    let resolve: () => void = () => undefined;
    const promise = new Promise<void>((settle) => {
        resolve = settle;
    });
    return { promise, resolve };
}

function wait(ms: number, signal?: AbortSignal): Promise<void> {
    return new Promise((resolve) => {
        if (ms <= 0 || signal?.aborted === true) {
            resolve();
            return;
        }
        let timer: ReturnType<typeof setTimeout> | null = null;
        const finish = () => {
            if (timer !== null) {
                clearTimeout(timer);
                timer = null;
            }
            signal?.removeEventListener("abort", onAbort);
            resolve();
        };
        const onAbort = () => finish();
        timer = setTimeout(finish, ms);
        signal?.addEventListener("abort", onAbort, { once: true });
    });
}

type LineSink = (line: string) => void;

class LineBuffer {
    private readonly decoder = new StringDecoder("utf8");
    private pending = "";

    constructor(private readonly sink: LineSink) {}

    push(chunk: Buffer | string): void {
        this.pending += typeof chunk === "string" ? chunk : this.decoder.write(chunk);
        this.drain();
    }

    flush(): void {
        this.pending += this.decoder.end();
        this.drain();
        if (this.pending.length > 0) {
            const line = this.pending;
            this.pending = "";
            this.sink(line);
        }
    }

    private drain(): void {
        let index = this.pending.indexOf("\n");
        while (index >= 0) {
            const line = this.pending.slice(0, index);
            this.pending = this.pending.slice(index + 1);
            this.sink(line);
            index = this.pending.indexOf("\n");
        }
    }
}

function defaultFetch(input: string, init?: { method?: string; headers?: Record<string, string>; signal?: AbortSignal }): Promise<FetchResponseLike> {
    return globalThis.fetch(input, init);
}

function isProvisionStep(value: unknown): value is ProvisionStepId {
    return typeof value === "string" && (PROVISION_STEP_IDS as readonly string[]).includes(value);
}

function isLocalServerStatus(value: unknown): value is LocalServerStatus {
    return (
        value === "stopped" ||
        value === "starting" ||
        value === "running" ||
        value === "restarting" ||
        value === "failed"
    );
}

function readStateFile(path: string): LocalServerState | null {
    try {
        const parsed: unknown = JSON.parse(readFileSync(path, "utf8"));
        if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
            return null;
        }
        const record = parsed as Record<string, unknown>;
        if (!isLocalServerStatus(record["status"])) {
            return null;
        }
        const completedRaw = record["completedSteps"];
        const completedSteps = Array.isArray(completedRaw) ? completedRaw.filter(isProvisionStep) : [];
        const portRaw = record["port"];
        const port = typeof portRaw === "number" && Number.isInteger(portRaw) ? portRaw : null;
        const version = typeof record["version"] === "string" ? record["version"] : null;
        const lastError = typeof record["lastError"] === "string" ? record["lastError"] : null;
        const updatedAt = typeof record["updatedAt"] === "string" ? record["updatedAt"] : null;
        return {
            status: record["status"],
            port,
            version,
            lastError,
            updatedAt,
            completedSteps,
        };
    } catch {
        return null;
    }
}

function errorMessage(error: unknown): string {
    if (error instanceof Error) {
        return error.message;
    }
    return String(error);
}

function looksLikePortInUse(text: string): boolean {
    return /address already in use|EADDRINUSE|only one usage of each socket address|port is already in use/i.test(text);
}

function describeExit(code: number | null, signal: NodeJS.Signals | null): string {
    if (signal !== null) {
        return `server exited with signal ${signal}`;
    }
    return `server exited with code ${code ?? "unknown"}`;
}

function hasExited(child: ChildProcess): boolean {
    return child.exitCode !== null || child.signalCode !== null;
}

const SECRET_ENV_PATTERN = /(?:key|token|secret|password|passwd|credential|authorization)/i;

export function secretValuesFromEnv(env: LocalServerEnv): string[] {
    const values: string[] = [];
    for (const [name, value] of Object.entries(env)) {
        if (SECRET_ENV_PATTERN.test(name) && typeof value === "string" && value.length >= 6) {
            values.push(value);
        }
    }
    return values;
}

function isPortFree(port: number): Promise<boolean> {
    return new Promise((resolve) => {
        const server = createServer();
        server.unref();
        server.once("error", () => resolve(false));
        server.once("listening", () => {
            server.close(() => resolve(true));
        });
        try {
            server.listen({ port, host: "127.0.0.1", exclusive: true });
        } catch {
            resolve(false);
        }
    });
}

function runVersionCheck(binaryPath: string, env: LocalServerEnv, timeoutMs: number): Promise<string | null> {
    return new Promise((resolve) => {
        let output = "";
        let settled = false;
        let timer: ReturnType<typeof setTimeout> | null = null;
        const finish = (value: string | null) => {
            if (settled) {
                return;
            }
            settled = true;
            if (timer !== null) {
                clearTimeout(timer);
                timer = null;
            }
            resolve(value);
        };
        let child: ChildProcess;
        try {
            child = spawn(binaryPath, ["--version"], {
                env: { ...env },
                windowsHide: true,
                detached: false,
                stdio: ["ignore", "pipe", "pipe"],
            });
        } catch {
            finish(null);
            return;
        }
        timer = setTimeout(() => {
            try {
                child.kill();
            } catch {
                void 0;
            }
            finish(null);
        }, timeoutMs);
        child.stdout?.on("data", (chunk: Buffer | string) => {
            output += chunk.toString();
        });
        child.stderr?.on("data", (chunk: Buffer | string) => {
            if (output.length === 0) {
                output += chunk.toString();
            }
        });
        child.once("error", () => finish(null));
        child.once("close", (code) => {
            if (code !== 0) {
                finish(null);
                return;
            }
            const line =
                output
                    .split(/\r?\n/)
                    .map((item) => item.trim())
                    .find((item) => item !== "") ?? null;
            finish(line);
        });
    });
}

async function requestText(
    fetchImpl: FetchLike,
    url: string,
    timeoutMs: number,
): Promise<{ status: number; body: string } | null> {
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout> | null = null;
    try {
        const timeout = new Promise<null>((resolve) => {
            timer = setTimeout(() => {
                controller.abort();
                resolve(null);
            }, Math.max(1, timeoutMs));
        });
        const request = fetchImpl(url, {
            method: "GET",
            headers: { Accept: "application/json, text/plain;q=0.9, */*;q=0.1" },
            signal: controller.signal,
        })
            .then(async (response) => ({ status: response.status, body: await response.text() }))
            .catch(() => null);
        return await Promise.race([request, timeout]);
    } catch {
        return null;
    } finally {
        if (timer !== null) {
            clearTimeout(timer);
        }
    }
}

async function probeHealthy(baseUrl: string, fetchImpl: FetchLike, timeoutMs: number): Promise<boolean> {
    const health = await requestText(fetchImpl, `${baseUrl}/healthz`, timeoutMs);
    if (health === null || health.status !== 200) {
        return false;
    }
    const config = await requestText(fetchImpl, `${baseUrl}/admin/v1/ui-config`, timeoutMs);
    if (config === null || config.status !== 200) {
        return false;
    }
    try {
        const parsed: unknown = JSON.parse(config.body);
        if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
            return false;
        }
        return typeof (parsed as Record<string, unknown>)["product_name"] === "string";
    } catch {
        return false;
    }
}

export class LocalServerSupervisor {
    private readonly binaryPath: string;
    private readonly configPath: string;
    private readonly serverDir: string;
    private readonly port: number;
    private readonly envProvider: () => LocalServerEnv;
    private readonly platform: NodeJS.Platform;
    private readonly fetchImpl: FetchLike;
    private readonly healthTimeoutMs: number;
    private readonly healthPollMs: number;
    private readonly healthRequestTimeoutMs: number;
    private readonly versionTimeoutMs: number;
    private readonly stopTimeoutMs: number;
    private readonly killTimeoutMs: number;
    private readonly quitTimeoutMs: number;
    private readonly backoffMs: readonly number[];
    private readonly crashWindowMs: number;
    private readonly maxCrashes: number;
    private readonly recentLinesLimit: number;
    private readonly statePath: string;
    private readonly logPath: string;
    private readonly now: () => number;
    private readonly log: ServerLog;
    private readonly listeners = new Set<SupervisorStateListener>();

    private status: LocalServerStatus = "stopped";
    private portValue: number;
    private version: string | null = null;
    private lastError: string | null = null;
    private errorCode: SupervisorErrorCode | null = null;
    private updatedAt: string | null = null;
    private completedSteps: ProvisionStepId[] = [];
    private token = 0;
    private stopRequested = false;
    private attempt: Attempt | null = null;
    private child: ChildProcess | null = null;
    private childExit: ExitWaiter | null = null;
    private restartTimer: ReturnType<typeof setTimeout> | null = null;
    private crashTimes: number[] = [];
    private launchPromise: Promise<void> | null = null;
    private versionChecked = false;
    private tempCounter = 0;

    constructor(options: SupervisorOptions) {
        if (!Number.isInteger(options.port) || options.port <= 0) {
            throw new Error("invalid server port");
        }
        this.binaryPath = options.binaryPath;
        this.configPath = options.configPath;
        this.serverDir = options.serverDir;
        this.port = options.port;
        this.portValue = options.port;
        this.envProvider = options.env;
        this.platform = options.platform ?? process.platform;
        this.fetchImpl = options.fetch ?? defaultFetch;
        this.healthTimeoutMs = options.healthTimeoutMs ?? HEALTH_CHECK_TIMEOUT_MS;
        this.healthPollMs = options.healthPollMs ?? HEALTH_POLL_INTERVAL_MS;
        this.healthRequestTimeoutMs = options.healthRequestTimeoutMs ?? HEALTH_REQUEST_TIMEOUT_MS;
        this.versionTimeoutMs = options.versionTimeoutMs ?? VERSION_CHECK_TIMEOUT_MS;
        this.stopTimeoutMs = options.stopTimeoutMs ?? STOP_STDIN_TIMEOUT_MS;
        this.killTimeoutMs = options.killTimeoutMs ?? STOP_KILL_TIMEOUT_MS;
        this.quitTimeoutMs = options.quitTimeoutMs ?? STOP_QUIT_TIMEOUT_MS;
        this.backoffMs = options.backoffMs ?? CRASH_BACKOFF_MS;
        this.crashWindowMs = options.crashWindowMs ?? CRASH_WINDOW_MS;
        this.maxCrashes = options.maxCrashes ?? MAX_CRASHES;
        this.recentLinesLimit = options.recentLines ?? RECENT_LOG_LINES;
        this.now = options.now ?? (() => Date.now());
        const paths = buildServerPaths(options.serverDir, this.platform);
        this.statePath = options.statePath ?? paths.statePath;
        this.logPath = options.logPath ?? paths.logPath;
        this.log = createServerLog({
            logPath: this.logPath,
            maxBytes: options.logMaxBytes ?? DEFAULT_LOG_MAX_BYTES,
            maxFiles: options.logMaxFiles ?? DEFAULT_LOG_MAX_FILES,
            recentLines: this.recentLinesLimit,
        });
        const persisted = readStateFile(this.statePath);
        if (persisted !== null) {
            this.version = persisted.version;
            this.updatedAt = persisted.updatedAt;
            this.completedSteps = [...persisted.completedSteps];
        }
        if (options.onStateChange !== undefined) {
            this.listeners.add(options.onStateChange);
        }
    }

    getState(): SupervisorState {
        return {
            status: this.status,
            port: this.portValue,
            version: this.version,
            lastError: this.lastError,
            updatedAt: this.updatedAt,
            completedSteps: [...this.completedSteps],
            errorCode: this.errorCode,
            recentLog: this.log.recentLines(this.recentLinesLimit),
        };
    }

    onStateChange(listener: SupervisorStateListener): () => void {
        this.listeners.add(listener);
        return () => {
            this.listeners.delete(listener);
        };
    }

    async start(): Promise<SupervisorState> {
        if (this.status === "restarting") {
            await this.stop();
        }
        if (this.status === "running" || this.status === "starting") {
            if (this.launchPromise !== null) {
                await this.launchPromise;
            }
            return this.getState();
        }
        this.cancelRestart();
        const token = ++this.token;
        this.stopRequested = false;
        this.crashTimes = [];
        this.versionChecked = false;
        this.errorCode = null;
        this.lastError = null;
        this.portValue = this.port;
        this.setStatus("starting");
        try {
            const launched = this.launch(token, "starting");
            this.launchPromise = launched;
            await launched;
        } finally {
            this.launchPromise = null;
        }
        return this.getState();
    }

    async stop(): Promise<SupervisorState> {
        return this.shutdown(this.quitTimeoutMs);
    }

    async stopForQuit(): Promise<SupervisorState> {
        return this.shutdown(this.quitTimeoutMs);
    }

    async restart(): Promise<SupervisorState> {
        await this.stop();
        return this.start();
    }

    private launch(token: number, status: LocalServerStatus): Promise<void> {
        return new Promise<void>((resolveLaunch) => {
            let resolveAttempt: (outcome: AttemptOutcome) => void = () => undefined;
            const outcome = new Promise<AttemptOutcome>((resolve) => {
                resolveAttempt = resolve;
            });
            const attempt: Attempt = {
                token,
                abort: new AbortController(),
                settled: false,
                exited: false,
                closingForFailure: false,
                spawnError: null,
                child: null,
                exit: null,
                outputLines: [],
                resolve: resolveAttempt,
            };
            this.attempt = attempt;
            if (this.status !== status) {
                this.setStatus(status);
            }
            void outcome.then(() => resolveLaunch());
            void this.runAttempt(attempt).catch((error: unknown) => {
                if (attempt.token === this.token && !this.stopRequested && !attempt.settled) {
                    this.failAttempt(attempt, "spawn_failed", errorMessage(error));
                } else if (!attempt.settled) {
                    this.settleAttempt(attempt, "stopped");
                }
                resolveLaunch();
            });
        });
    }

    private setStatus(status: LocalServerStatus): void {
        this.status = status;
        this.updatedAt = new Date(this.now()).toISOString();
        this.persistState();
        this.emitState();
    }

    private settleAttempt(attempt: Attempt, outcome: AttemptOutcome): void {
        if (attempt.settled) {
            return;
        }
        attempt.settled = true;
        attempt.abort.abort();
        if (this.attempt === attempt) {
            this.attempt = null;
        }
        attempt.resolve(outcome);
    }

    private failAttempt(attempt: Attempt, code: SupervisorErrorCode, message: string): void {
        if (attempt.token !== this.token || this.stopRequested) {
            this.settleAttempt(attempt, "stopped");
            return;
        }
        if (attempt.settled) {
            return;
        }
        this.errorCode = code;
        this.lastError = message;
        this.setStatus("failed");
        this.settleAttempt(attempt, "failed");
    }

    private failRunning(code: SupervisorErrorCode, message: string): void {
        this.errorCode = code;
        this.lastError = message;
        this.setStatus("failed");
    }

    private async runAttempt(attempt: Attempt): Promise<void> {
        const token = attempt.token;
        const isCurrent = () =>
            !attempt.settled && attempt.token === this.token && !this.stopRequested && token === this.token;
        const env = { ...this.envProvider() };
        this.log.setSecretValues(secretValuesFromEnv(env));
        if (!this.versionChecked) {
            const version = await runVersionCheck(this.binaryPath, env, this.versionTimeoutMs);
            if (!isCurrent()) {
                this.settleAttempt(attempt, "stopped");
                return;
            }
            this.versionChecked = true;
            if (version !== this.version) {
                this.version = version;
                this.updatedAt = new Date(this.now()).toISOString();
                this.portValue = this.port;
                this.persistState();
                this.emitState();
            }
        }
        const portFree = await isPortFree(this.port);
        if (!isCurrent()) {
            this.settleAttempt(attempt, "stopped");
            return;
        }
        if (!portFree) {
            this.failAttempt(attempt, "port_in_use", `port ${this.port} is already in use`);
            return;
        }
        if (!isCurrent()) {
            this.settleAttempt(attempt, "stopped");
            return;
        }
        let child: ChildProcess;
        try {
            child = spawn(
                this.binaryPath,
                ["--config", this.configPath, "serve", "--stop-on-stdin-eof"],
                {
                    cwd: this.serverDir,
                    env,
                    windowsHide: true,
                    detached: false,
                    stdio: ["pipe", "pipe", "pipe"],
                },
            );
        } catch (error) {
            this.failAttempt(attempt, "spawn_failed", `could not start the server binary: ${errorMessage(error)}`);
            return;
        }
        attempt.child = child;
        this.child = child;
        const exit = createExitWaiter();
        attempt.exit = exit;
        this.childExit = exit;
        const stdout = new LineBuffer((line) => this.recordLine(attempt, line));
        const stderr = new LineBuffer((line) => this.recordLine(attempt, line));
        const flush = () => {
            stdout.flush();
            stderr.flush();
        };
        child.stdout?.on("data", (chunk: Buffer | string) => stdout.push(chunk));
        child.stderr?.on("data", (chunk: Buffer | string) => stderr.push(chunk));
        child.stdin?.on("error", () => undefined);
        child.once("error", (error: Error) => {
            flush();
            exit.resolve();
            if (this.child === child) {
                this.child = null;
                this.childExit = null;
            }
            attempt.spawnError = error instanceof Error ? error : new Error(String(error));
            if (attempt.settled || attempt.token !== this.token || attempt.closingForFailure) {
                return;
            }
            if (this.stopRequested) {
                this.settleAttempt(attempt, "stopped");
                return;
            }
            this.failAttempt(attempt, "spawn_failed", `could not start the server binary: ${attempt.spawnError.message}`);
        });
        child.once("close", (code, signal) => {
            flush();
            exit.resolve();
            this.handleChildClose(attempt, child, code, signal);
        });
        const baseUrl = `http://127.0.0.1:${this.port}`;
        const outcome = await this.waitForHealthy(attempt, baseUrl);
        if (!isCurrent()) {
            this.settleAttempt(attempt, "stopped");
            return;
        }
        if (attempt.exited) {
            if (!attempt.settled) {
                this.handleUnexpectedExit(attempt, "server exited during startup");
            }
            return;
        }
        if (outcome === "healthy") {
            this.errorCode = null;
            this.lastError = null;
            this.log.setSecretValues(secretValuesFromEnv(env));
            this.setStatus("running");
            this.settleAttempt(attempt, "running");
            return;
        }
        if (outcome === "timeout") {
            attempt.closingForFailure = true;
            await this.terminateProcess(child, exit.promise, this.stopTimeoutMs + this.killTimeoutMs);
            if (this.child === child) {
                this.child = null;
                this.childExit = null;
            }
            if (attempt.token !== this.token || this.stopRequested) {
                this.settleAttempt(attempt, "stopped");
                return;
            }
            this.failAttempt(
                attempt,
                "health_timeout",
                `the server did not become healthy within ${this.healthTimeoutMs} ms`,
            );
            return;
        }
        if (!attempt.settled) {
            this.settleAttempt(attempt, "stopped");
        }
    }

    private recordLine(attempt: Attempt, rawLine: string): void {
        const line = rawLine.endsWith("\r") ? rawLine.slice(0, -1) : rawLine;
        if (line.length === 0) {
            return;
        }
        this.log.appendLine(line);
        attempt.outputLines.push(line);
        if (attempt.outputLines.length > 200) {
            attempt.outputLines.splice(0, attempt.outputLines.length - 200);
        }
    }

    private async waitForHealthy(
        attempt: Attempt,
        baseUrl: string,
    ): Promise<"healthy" | "timeout" | "aborted"> {
        const deadline = this.now() + this.healthTimeoutMs;
        while (
            !attempt.settled &&
            !attempt.exited &&
            !attempt.abort.signal.aborted &&
            !this.stopRequested &&
            attempt.token === this.token
        ) {
            const remaining = deadline - this.now();
            if (remaining <= 0) {
                break;
            }
            const healthy = await probeHealthy(
                baseUrl,
                this.fetchImpl,
                Math.min(this.healthRequestTimeoutMs, remaining),
            );
            if (
                attempt.settled ||
                attempt.exited ||
                attempt.abort.signal.aborted ||
                this.stopRequested ||
                attempt.token !== this.token
            ) {
                return "aborted";
            }
            if (healthy) {
                return "healthy";
            }
            const waitRemaining = deadline - this.now();
            if (waitRemaining <= 0) {
                break;
            }
            await wait(Math.min(this.healthPollMs, waitRemaining), attempt.abort.signal);
        }
        if (
            attempt.settled ||
            attempt.exited ||
            attempt.abort.signal.aborted ||
            this.stopRequested ||
            attempt.token !== this.token
        ) {
            return "aborted";
        }
        return "timeout";
    }

    private handleChildClose(
        attempt: Attempt,
        child: ChildProcess,
        code: number | null,
        signal: NodeJS.Signals | null,
    ): void {
        if (this.child === child) {
            this.child = null;
            this.childExit = null;
        }
        if (attempt.token !== this.token || this.stopRequested || attempt.closingForFailure) {
            return;
        }
        if (attempt.spawnError !== null) {
            return;
        }
        attempt.exited = true;
        const description = describeExit(code, signal);
        if (!attempt.settled) {
            if (looksLikePortInUse(attempt.outputLines.join("\n"))) {
                this.failAttempt(attempt, "port_in_use", `port ${this.port} is already in use`);
                return;
            }
            this.handleUnexpectedExit(attempt, description);
            return;
        }
        if (this.status === "running") {
            this.handleCrash(description);
        }
    }

    private handleUnexpectedExit(attempt: Attempt, description: string): void {
        if (attempt.token !== this.token || this.stopRequested) {
            this.settleAttempt(attempt, "stopped");
            return;
        }
        if (looksLikePortInUse(attempt.outputLines.join("\n"))) {
            this.failAttempt(attempt, "port_in_use", `port ${this.port} is already in use`);
            return;
        }
        this.handleCrash(description);
        if (!attempt.settled) {
            this.settleAttempt(attempt, "failed");
        }
    }

    private handleCrash(description: string): void {
        if (this.stopRequested) {
            return;
        }
        const current = this.now();
        this.crashTimes = this.crashTimes.filter((timestamp) => current - timestamp <= this.crashWindowMs);
        this.crashTimes.push(current);
        if (this.crashTimes.length >= this.maxCrashes) {
            this.failRunning(
                "crash_loop",
                `server crashed ${this.crashTimes.length} times within ${this.crashWindowMs} ms: ${description}`,
            );
            this.settleActiveAttempt("failed");
            return;
        }
        const backoffIndex = Math.min(this.crashTimes.length - 1, this.backoffMs.length - 1);
        const backoff = this.backoffMs[backoffIndex] ?? 0;
        this.errorCode = null;
        this.lastError = description;
        this.setStatus("restarting");
        this.settleActiveAttempt("restarting");
        this.scheduleRestart(this.token, backoff);
    }

    private settleActiveAttempt(outcome: AttemptOutcome): void {
        if (this.attempt !== null) {
            this.settleAttempt(this.attempt, outcome);
        }
    }

    private scheduleRestart(token: number, backoffMs: number): void {
        this.cancelRestart();
        const timer = setTimeout(() => {
            this.restartTimer = null;
            if (token !== this.token || this.stopRequested) {
                return;
            }
            void this.launch(token, "restarting").catch(() => undefined);
        }, Math.max(0, backoffMs));
        this.restartTimer = timer;
    }

    private cancelRestart(): void {
        if (this.restartTimer !== null) {
            clearTimeout(this.restartTimer);
            this.restartTimer = null;
        }
    }

    private async shutdown(maxWaitMs: number): Promise<SupervisorState> {
        const token = ++this.token;
        this.stopRequested = true;
        this.cancelRestart();
        if (this.attempt !== null) {
            const attempt = this.attempt;
            attempt.abort.abort();
            this.settleAttempt(attempt, "stopped");
        }
        const child = this.child;
        const exit = this.childExit;
        this.child = null;
        this.childExit = null;
        if (child !== null && exit !== null) {
            await this.terminateProcess(child, exit.promise, maxWaitMs);
        }
        if (this.attempt !== null) {
            this.settleAttempt(this.attempt, "stopped");
        }
        if (token === this.token) {
            this.errorCode = null;
            this.lastError = null;
            this.setStatus("stopped");
        }
        return this.getState();
    }

    private async terminateProcess(child: ChildProcess, exit: Promise<void>, maxWaitMs: number): Promise<void> {
        if (hasExited(child)) {
            return;
        }
        const startedAt = Date.now();
        const deadline = startedAt + Math.max(0, maxWaitMs);
        try {
            child.stdin?.end();
        } catch {
            void 0;
        }
        const gracefulEnd = Math.min(startedAt + this.stopTimeoutMs, deadline);
        if (await this.waitForExit(child, exit, gracefulEnd)) {
            return;
        }
        this.sendSignal(child, this.platform === "win32" ? null : "SIGINT");
        const killEnd = Math.min(Date.now() + this.killTimeoutMs, deadline);
        if (await this.waitForExit(child, exit, killEnd)) {
            return;
        }
        this.sendSignal(child, "SIGKILL");
        await this.waitForExit(child, exit, Math.min(deadline, Date.now() + 250));
    }

    private sendSignal(child: ChildProcess, signal: NodeJS.Signals | null): void {
        try {
            if (signal === null) {
                child.kill();
            } else {
                child.kill(signal);
            }
        } catch {
            void 0;
        }
    }

    private async waitForExit(child: ChildProcess, exit: Promise<void>, endTime: number): Promise<boolean> {
        if (hasExited(child)) {
            return true;
        }
        const remaining = endTime - Date.now();
        if (remaining <= 0) {
            return false;
        }
        return new Promise<boolean>((resolve) => {
            let done = false;
            const finish = (value: boolean) => {
                if (done) {
                    return;
                }
                done = true;
                clearTimeout(timer);
                resolve(value);
            };
            const timer = setTimeout(() => finish(false), remaining);
            void exit.then(() => finish(true));
        });
    }

    private persistState(): void {
        try {
            mkdirSync(dirname(this.statePath), { recursive: true, mode: 0o700 });
            const persisted = readStateFile(this.statePath);
            if (persisted !== null) {
                this.completedSteps = [...persisted.completedSteps];
            }
            const payload: LocalServerState = {
                status: this.status,
                port: this.portValue,
                version: this.version,
                lastError: this.lastError,
                updatedAt: this.updatedAt,
                completedSteps: this.completedSteps,
            };
            const tempPath = `${this.statePath}.tmp-${process.pid}-${++this.tempCounter}`;
            writeFileSync(tempPath, `${JSON.stringify(payload, null, 2)}\n`, {
                encoding: "utf8",
                mode: 0o600,
            });
            renameSync(tempPath, this.statePath);
        } catch {
            void 0;
        }
    }

    private emitState(): void {
        if (this.listeners.size === 0) {
            return;
        }
        const snapshot = this.getState();
        for (const listener of [...this.listeners]) {
            listener(snapshot);
        }
    }
}

export function createLocalServerSupervisor(options: SupervisorOptions): LocalServerSupervisor {
    return new LocalServerSupervisor(options);
}
