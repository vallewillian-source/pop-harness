import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, describe, expect, it } from "vitest";
import { renderPophToml } from "./config-file.js";
import {
    CRASH_BACKOFF_MS,
    CRASH_WINDOW_MS,
    HEALTH_CHECK_TIMEOUT_MS,
    LocalServerSupervisor,
    MAX_CRASHES,
    STOP_KILL_TIMEOUT_MS,
    STOP_QUIT_TIMEOUT_MS,
    STOP_STDIN_TIMEOUT_MS,
    createLocalServerSupervisor,
    type SupervisorOptions,
    type SupervisorState,
} from "./supervisor.js";
import type { ProvisionStepId } from "./types.js";

const fixturePath = fileURLToPath(new URL("./__fixtures__/fake-serve.mjs", import.meta.url));
const cleanups: Array<() => Promise<void> | void> = [];

type TraceEvent = {
    at: number;
    pid: number;
    event: string;
    args?: string[];
    port?: number;
    code?: number;
};

function delay(ms: number): Promise<void> {
    return new Promise((resolve) => {
        setTimeout(resolve, ms);
    });
}

async function waitFor<T>(predicate: () => T | null | undefined | false, timeoutMs = 6000): Promise<T> {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        const value = predicate();
        if (value !== null && value !== undefined && value !== false) {
            return value;
        }
        await delay(10);
    }
    throw new Error("condition not met within timeout");
}

async function waitForState(
    supervisor: LocalServerSupervisor,
    predicate: (state: SupervisorState) => boolean,
    timeoutMs = 6000,
): Promise<SupervisorState> {
    return waitFor(() => {
        const state = supervisor.getState();
        return predicate(state) ? state : null;
    }, timeoutMs);
}

function isPidAlive(pid: number): boolean {
    if (!Number.isInteger(pid) || pid <= 0) {
        return false;
    }
    try {
        process.kill(pid, 0);
        return true;
    } catch (error) {
        return error !== null && typeof error === "object" && (error as NodeJS.ErrnoException).code === "EPERM";
    }
}

async function waitForPidDead(pid: number, timeoutMs = 2000): Promise<void> {
    await waitFor(() => !isPidAlive(pid), timeoutMs);
}

function freePort(): Promise<number> {
    return new Promise((resolve, reject) => {
        const server = createServer();
        server.once("error", reject);
        server.listen(0, "127.0.0.1", () => {
            const address = server.address();
            if (address === null || typeof address === "string") {
                server.close();
                reject(new Error("could not read the free port"));
                return;
            }
            const port = address.port;
            server.close((error) => {
                if (error) {
                    reject(error);
                    return;
                }
                resolve(port);
            });
        });
    });
}

function writeWrapper(root: string): string {
    if (process.platform === "win32") {
        const wrapperPath = join(root, "fake-serve.cmd");
        writeFileSync(wrapperPath, `@echo off\r\n"${process.execPath}" "${fixturePath}" %*\r\n`);
        return wrapperPath;
    }
    const wrapperPath = join(root, "fake-serve");
    writeFileSync(
        wrapperPath,
        `#!/bin/sh\nexec "${process.execPath}" "${fixturePath}" "$@"\n`,
        { mode: 0o755 },
    );
    chmodSync(wrapperPath, 0o755);
    return wrapperPath;
}

function readTrace(tracePath: string): TraceEvent[] {
    if (!existsSync(tracePath)) {
        return [];
    }
    return readFileSync(tracePath, "utf8")
        .split("\n")
        .filter((line) => line.trim() !== "")
        .map((line) => JSON.parse(line) as TraceEvent);
}

function readStateFile(statePath: string): Record<string, unknown> {
    return JSON.parse(readFileSync(statePath, "utf8")) as Record<string, unknown>;
}

type FakeSetupOptions = {
    port?: number;
    env?: Record<string, string>;
    completedSteps?: ProvisionStepId[];
    supervisor?: Partial<SupervisorOptions>;
};

type FakeSetup = {
    root: string;
    serverDir: string;
    configPath: string;
    tracePath: string;
    statePath: string;
    logPath: string;
    port: number;
    supervisor: LocalServerSupervisor;
    env: Record<string, string>;
    setEnv: (patch: Record<string, string>) => void;
    envCalls: () => number;
    trace: () => TraceEvent[];
};

const LLM_SECRET = "llm-secret-value-abcdef123456";
const SHARED_SECRET = "exact-shared-secret-value-123";
const BEARER_TOKEN = "fake-token-abcdef0123456789";
const API_KEY = "fake-api-key-112233445566";

async function setupFake(options: FakeSetupOptions = {}): Promise<FakeSetup> {
    const root = mkdtempSync(join(tmpdir(), "poph-supervisor-"));
    const serverDir = join(root, "server");
    mkdirSync(serverDir, { recursive: true });
    const wrapperPath = writeWrapper(root);
    const port = options.port ?? (await freePort());
    const configPath = join(serverDir, "poph.toml");
    writeFileSync(
        configPath,
        renderPophToml({
            port,
            dataDirectory: join(serverDir, "data"),
            defaultLocale: "en-US",
        }),
        { mode: 0o600 },
    );
    const tracePath = join(root, "trace.jsonl");
    const statePath = join(serverDir, "state.json");
    const logPath = join(serverDir, "logs", "poph.log");
    if (options.completedSteps !== undefined) {
        writeFileSync(
            statePath,
            `${JSON.stringify(
                {
                    status: "stopped",
                    port: null,
                    version: null,
                    lastError: null,
                    updatedAt: null,
                    completedSteps: options.completedSteps,
                },
                null,
                2,
            )}\n`,
            { mode: 0o600 },
        );
    }
    const env: Record<string, string> = {
        PATH: process.env.PATH ?? "",
        HOME: join(root, "home"),
        FAKE_SERVE_TRACE: tracePath,
        FAKE_SERVE_PORT: String(port),
        FAKE_SERVE_SECRET: SHARED_SECRET,
        POPH_DESKTOP_LLM_KEY: LLM_SECRET,
        ...options.env,
    };
    let envCalls = 0;
    const supervisor = new LocalServerSupervisor({
        binaryPath: wrapperPath,
        configPath,
        serverDir,
        port,
        env: () => {
            envCalls += 1;
            return { ...env };
        },
        healthTimeoutMs: 3000,
        healthPollMs: 5,
        healthRequestTimeoutMs: 200,
        versionTimeoutMs: 2000,
        stopTimeoutMs: 150,
        killTimeoutMs: 100,
        quitTimeoutMs: 400,
        backoffMs: [40, 60, 80, 100, 120],
        crashWindowMs: 5000,
        ...options.supervisor,
    });
    cleanups.push(async () => {
        try {
            await supervisor.stopForQuit();
        } catch {
            void 0;
        }
        rmSync(root, { recursive: true, force: true });
    });
    return {
        root,
        serverDir,
        configPath,
        tracePath,
        statePath,
        logPath,
        port,
        supervisor,
        env,
        setEnv: (patch) => {
            Object.assign(env, patch);
        },
        envCalls: () => envCalls,
        trace: () => readTrace(tracePath),
    };
}

afterEach(async () => {
    for (const cleanup of cleanups.splice(0).reverse()) {
        await cleanup();
    }
});

describe("lifecycle constants", () => {
    it("exposes the documented limits", () => {
        expect(HEALTH_CHECK_TIMEOUT_MS).toBe(25_000);
        expect(CRASH_BACKOFF_MS).toEqual([1_000, 2_000, 5_000, 10_000, 30_000]);
        expect(CRASH_WINDOW_MS).toBe(5 * 60 * 1_000);
        expect(MAX_CRASHES).toBe(5);
        expect(STOP_STDIN_TIMEOUT_MS).toBe(10_000);
        expect(STOP_KILL_TIMEOUT_MS).toBe(2_000);
        expect(STOP_QUIT_TIMEOUT_MS).toBe(12_000);
    });
});

describe("LocalServerSupervisor start and stop", () => {
    it("starts healthy, records version and args, redacts output and stops on stdin eof", async () => {
        const states: string[] = [];
        const fake = await setupFake({
            completedSteps: ["config", "migrate"],
            supervisor: {
                onStateChange: (state) => {
                    states.push(state.status);
                },
            },
        });
        const started = await fake.supervisor.start();
        expect(started.status).toBe("running");
        expect(started.port).toBe(fake.port);
        expect(started.version).toBe("poph 9.9.9");
        expect(started.errorCode).toBeNull();
        expect(started.lastError).toBeNull();
        expect(started.completedSteps).toEqual(["config", "migrate"]);
        expect(fake.envCalls()).toBe(1);
        expect(states).toContain("starting");
        expect(states).toContain("running");

        const trace = fake.trace();
        const startEvent = trace.find((event) => event.event === "start");
        expect(startEvent).toBeDefined();
        expect(startEvent?.args).toEqual([
            "--config",
            fake.configPath,
            "serve",
            "--stop-on-stdin-eof",
        ]);
        expect(trace.some((event) => event.event === "health-request")).toBe(true);
        expect(trace.some((event) => event.event === "ui-config-request")).toBe(true);
        const listenEvent = trace.find((event) => event.event === "listen");
        expect(listenEvent?.pid).toBeGreaterThan(0);

        const persisted = readStateFile(fake.statePath);
        expect(persisted["status"]).toBe("running");
        expect(persisted["port"]).toBe(fake.port);
        expect(persisted["version"]).toBe("poph 9.9.9");
        expect(persisted["lastError"]).toBeNull();
        expect(persisted["completedSteps"]).toEqual(["config", "migrate"]);
        expect(typeof persisted["updatedAt"]).toBe("string");

        const logContent = readFileSync(fake.logPath, "utf8");
        expect(logContent).toContain("listening on");
        expect(logContent).toContain("[redacted]");
        expect(logContent).not.toContain(LLM_SECRET);
        expect(logContent).not.toContain(SHARED_SECRET);
        expect(logContent).not.toContain(BEARER_TOKEN);
        expect(logContent).not.toContain(API_KEY);
        expect(started.recentLog.join("\n")).not.toContain(LLM_SECRET);
        expect(started.recentLog.join("\n")).not.toContain(SHARED_SECRET);

        const stopped = await fake.supervisor.stop();
        expect(stopped.status).toBe("stopped");
        expect(stopped.errorCode).toBeNull();
        expect(stopped.lastError).toBeNull();
        const afterStop = fake.trace();
        const names = afterStop.map((event) => event.event);
        expect(names).toContain("stdin-eof");
        expect(names.indexOf("stdin-eof")).toBeLessThan(names.indexOf("shutdown"));
        expect(names).not.toContain("SIGINT");
        expect(names).not.toContain("SIGTERM");
        const pid = listenEvent?.pid ?? 0;
        await waitForPidDead(pid);
        expect(readStateFile(fake.statePath)["status"]).toBe("stopped");

        const restarted = await fake.supervisor.start();
        expect(restarted.status).toBe("running");
        expect(fake.envCalls()).toBe(2);
        await fake.supervisor.stop();
    });

    it("creates supervisors through the factory", async () => {
        const fake = await setupFake();
        expect(createLocalServerSupervisor).toBeTypeOf("function");
        expect(fake.supervisor.getState().status).toBe("stopped");
    });
});

describe("LocalServerSupervisor port conflicts", () => {
    it("fails with port_in_use before spawning when the port is occupied", async () => {
        const blocker = createServer();
        const port = await new Promise<number>((resolve, reject) => {
            blocker.once("error", reject);
            blocker.listen(0, "127.0.0.1", () => {
                const address = blocker.address();
                if (address === null || typeof address === "string") {
                    reject(new Error("could not bind the blocker"));
                    return;
                }
                resolve(address.port);
            });
        });
        cleanups.push(
            () =>
                new Promise<void>((resolve) => {
                    blocker.close(() => resolve());
                }),
        );
        const fake = await setupFake({ port });
        const state = await fake.supervisor.start();
        expect(state.status).toBe("failed");
        expect(state.errorCode).toBe("port_in_use");
        expect(state.lastError).toContain("already in use");
        expect(fake.trace().some((event) => event.event === "start")).toBe(false);
        const persisted = readStateFile(fake.statePath);
        expect(persisted["status"]).toBe("failed");
        expect(String(persisted["lastError"])).toContain("already in use");
    });

    it("maps a bind failure reported by the server to port_in_use without restarting", async () => {
        const fake = await setupFake({
            env: { FAKE_SERVE_MODE: "port-busy" },
            supervisor: { backoffMs: [20, 20, 20, 20, 20] },
        });
        const state = await fake.supervisor.start();
        expect(state.status).toBe("failed");
        expect(state.errorCode).toBe("port_in_use");
        expect(state.lastError).toContain("already in use");
        await delay(150);
        const starts = fake.trace().filter((event) => event.event === "start");
        expect(starts).toHaveLength(1);
        expect(fake.supervisor.getState().status).toBe("failed");
    });
});

describe("LocalServerSupervisor health timeout", () => {
    it("fails with health_timeout when healthz never answers 200", async () => {
        const fake = await setupFake({
            env: { FAKE_SERVE_MODE: "health-fail" },
            supervisor: {
                healthTimeoutMs: 1500,
                healthPollMs: 20,
                healthRequestTimeoutMs: 100,
                stopTimeoutMs: 100,
                killTimeoutMs: 60,
                quitTimeoutMs: 300,
            },
        });
        const startedAt = Date.now();
        const state = await fake.supervisor.start();
        expect(Date.now() - startedAt).toBeLessThan(3000);
        expect(state.status).toBe("failed");
        expect(state.errorCode).toBe("health_timeout");
        expect(state.lastError).toContain("did not become healthy");
        const trace = fake.trace();
        expect(trace.some((event) => event.event === "health-request")).toBe(true);
        expect(trace.some((event) => event.event === "ui-config-request")).toBe(false);
        const pid = trace.find((event) => event.event === "listen")?.pid ?? 0;
        await waitForPidDead(pid);
        expect(readStateFile(fake.statePath)["status"]).toBe("failed");
    });

    it("requires /admin/v1/ui-config before reporting running", async () => {
        const fake = await setupFake({
            env: { FAKE_SERVE_MODE: "ui-config-fail" },
            supervisor: {
                healthTimeoutMs: 1500,
                healthPollMs: 20,
                healthRequestTimeoutMs: 100,
                stopTimeoutMs: 100,
                killTimeoutMs: 60,
                quitTimeoutMs: 300,
            },
        });
        const state = await fake.supervisor.start();
        expect(state.status).toBe("failed");
        expect(state.errorCode).toBe("health_timeout");
        const trace = fake.trace();
        expect(trace.some((event) => event.event === "health-request")).toBe(true);
        expect(trace.some((event) => event.event === "ui-config-request")).toBe(true);
        const pid = trace.find((event) => event.event === "listen")?.pid ?? 0;
        await waitForPidDead(pid);
    });
});

describe("LocalServerSupervisor crash recovery", () => {
    it("restarts once after a crash and returns to running", async () => {
        const states: string[] = [];
        const fake = await setupFake({
            env: { FAKE_SERVE_CRASH_ONCE_FILE: join(tmpdir(), `poph-crash-once-${process.pid}-${Date.now()}`) },
            supervisor: {
                backoffMs: [60, 60, 60, 60, 60],
                onStateChange: (state) => {
                    states.push(state.status);
                },
            },
        });
        const crashMarker = fake.env["FAKE_SERVE_CRASH_ONCE_FILE"] ?? "";
        cleanups.push(() => {
            rmSync(crashMarker, { force: true });
        });
        const initial = await fake.supervisor.start();
        expect(initial.status).toBe("running");
        const recovered = await waitFor(() => {
            const starts = fake.trace().filter((event) => event.event === "start");
            if (starts.length < 2 || fake.supervisor.getState().status !== "running" || !states.includes("restarting")) {
                return null;
            }
            return starts;
        });
        expect(recovered).toHaveLength(2);
        const pids = recovered.map((event) => event.pid);
        expect(pids[0]).not.toBe(pids[1]);
        expect(states).toContain("restarting");
        await waitForPidDead(pids[0] ?? 0);
        const state = fake.supervisor.getState();
        expect(state.status).toBe("running");
        expect(state.errorCode).toBeNull();
        expect(state.lastError).toBeNull();
        await fake.supervisor.stop();
        await waitForPidDead(pids[1] ?? 0);
    });

    it("backs off and gives up after five crashes in the window", async () => {
        const states: string[] = [];
        const fake = await setupFake({
            env: { FAKE_SERVE_CRASH_AFTER_MS: "15" },
            supervisor: {
                backoffMs: [40, 60, 80, 100, 120],
                maxCrashes: 5,
                crashWindowMs: 5000,
                healthTimeoutMs: 3000,
                onStateChange: (state) => {
                    states.push(state.status);
                },
            },
        });
        await fake.supervisor.start();
        const failed = await waitForState(fake.supervisor, (state) => state.status === "failed", 8000);
        expect(failed.errorCode).toBe("crash_loop");
        expect(failed.lastError).toMatch(/crashed 5 times/);
        const trace = fake.trace();
        const starts = trace.filter((event) => event.event === "start");
        const crashes = trace.filter((event) => event.event === "crash");
        expect(starts).toHaveLength(5);
        expect(crashes).toHaveLength(5);
        const delays = [40, 60, 80, 100];
        for (let index = 0; index < delays.length; index += 1) {
            const crash = crashes[index];
            const nextStart = starts[index + 1];
            expect(crash).toBeDefined();
            expect(nextStart).toBeDefined();
            const gap = (nextStart?.at ?? 0) - (crash?.at ?? 0);
            expect(gap).toBeGreaterThanOrEqual((delays[index] ?? 0) - 10);
        }
        expect(states).toContain("restarting");
        expect(failed.recentLog.length).toBeLessThanOrEqual(40);
        expect(failed.recentLog.length).toBeGreaterThan(0);
        expect(failed.recentLog.join("\n")).toContain("simulated crash");
        const recent = failed.recentLog.join("\n");
        expect(recent).not.toContain(LLM_SECRET);
        expect(recent).not.toContain(SHARED_SECRET);
        expect(recent).not.toContain(BEARER_TOKEN);
        expect(recent).not.toContain(API_KEY);
        expect(recent).toContain("[redacted]");
        const persisted = readStateFile(fake.statePath);
        expect(persisted["status"]).toBe("failed");
        expect(String(persisted["lastError"])).toMatch(/crashed 5 times/);
    }, 20000);

    it("prunes crashes that fall outside the rolling window", async () => {
        const fake = await setupFake({
            env: { FAKE_SERVE_CRASH_AFTER_MS: "10" },
            supervisor: {
                backoffMs: [5],
                maxCrashes: 5,
                crashWindowMs: 50,
                healthTimeoutMs: 3000,
            },
        });
        await fake.supervisor.start();
        await waitFor(() => fake.trace().filter((event) => event.event === "start").length >= 6, 12000);
        expect(fake.supervisor.getState().status).not.toBe("failed");
        await fake.supervisor.stop();
    }, 20000);
});

describe("LocalServerSupervisor stop ordering", () => {
    it("waits for stdin eof before signalling SIGINT on unix", async () => {
        const fake = await setupFake({
            env: { FAKE_SERVE_IGNORE_STDIN_EOF: "1" },
            supervisor: { stopTimeoutMs: 150, killTimeoutMs: 100, quitTimeoutMs: 400 },
        });
        await fake.supervisor.start();
        const stopped = await fake.supervisor.stop();
        expect(stopped.status).toBe("stopped");
        const trace = fake.trace();
        const stdinEvent = trace.find((event) => event.event === "stdin-eof");
        const sigintEvent = trace.find((event) => event.event === "SIGINT");
        expect(stdinEvent).toBeDefined();
        if (process.platform !== "win32") {
            expect(sigintEvent).toBeDefined();
            expect(trace.some((event) => event.event === "SIGTERM")).toBe(false);
            expect((sigintEvent?.at ?? 0) - (stdinEvent?.at ?? 0)).toBeGreaterThanOrEqual(110);
        }
        const pid = trace.find((event) => event.event === "listen")?.pid ?? 0;
        await waitForPidDead(pid);
    });

    it("kills the child when it ignores stdin eof and SIGINT", async () => {
        const fake = await setupFake({
            env: { FAKE_SERVE_IGNORE_STDIN_EOF: "1", FAKE_SERVE_IGNORE_SIGINT: "1" },
            supervisor: { stopTimeoutMs: 80, killTimeoutMs: 80, quitTimeoutMs: 300 },
        });
        await fake.supervisor.start();
        const startedAt = Date.now();
        const stopped = await fake.supervisor.stop();
        const elapsed = Date.now() - startedAt;
        expect(stopped.status).toBe("stopped");
        expect(elapsed).toBeGreaterThanOrEqual(70);
        expect(elapsed).toBeLessThan(1500);
        const trace = fake.trace();
        expect(trace.some((event) => event.event === "stdin-eof")).toBe(true);
        if (process.platform !== "win32") {
            expect(trace.some((event) => event.event === "SIGINT")).toBe(true);
        }
        const pid = trace.find((event) => event.event === "listen")?.pid ?? 0;
        await waitForPidDead(pid, 1500);
    });

    it("bounds stopForQuit when the child ignores every graceful signal", async () => {
        const fake = await setupFake({
            env: { FAKE_SERVE_IGNORE_STDIN_EOF: "1", FAKE_SERVE_IGNORE_SIGINT: "1" },
            supervisor: { stopTimeoutMs: 5000, killTimeoutMs: 5000, quitTimeoutMs: 200 },
        });
        await fake.supervisor.start();
        const startedAt = Date.now();
        const stopped = await fake.supervisor.stopForQuit();
        const elapsed = Date.now() - startedAt;
        expect(stopped.status).toBe("stopped");
        expect(elapsed).toBeLessThan(800);
        const pid = fake.trace().find((event) => event.event === "listen")?.pid ?? 0;
        await waitForPidDead(pid, 1500);
    });
});

describe("LocalServerSupervisor logs", () => {
    it("rotates the captured log and keeps secrets out of files and recent lines", async () => {
        const fake = await setupFake({
            env: { FAKE_SERVE_LOG_LINES: "60", FAKE_SERVE_PAD: "20" },
            supervisor: {
                logMaxBytes: 400,
                logMaxFiles: 3,
                recentLines: 40,
            },
        });
        await fake.supervisor.start();
        await waitFor(() => existsSync(`${fake.logPath}.2`), 3000);
        await waitFor(() => {
            try {
                return readFileSync(fake.logPath, "utf8").includes("[redacted]");
            } catch {
                return false;
            }
        });
        const logsDir = join(fake.serverDir, "logs");
        const files = readdirSync(logsDir).sort();
        expect(files).toEqual(["poph.log", "poph.log.1", "poph.log.2"]);
        expect(existsSync(`${fake.logPath}.3`)).toBe(false);
        for (const name of files) {
            expect(statSync(join(logsDir, name)).size).toBeLessThanOrEqual(400);
        }
        const combined = files.map((name) => readFileSync(join(logsDir, name), "utf8")).join("");
        expect(combined).toContain("[redacted]");
        expect(combined).not.toContain(LLM_SECRET);
        expect(combined).not.toContain(SHARED_SECRET);
        expect(combined).not.toContain(BEARER_TOKEN);
        expect(combined).not.toContain(API_KEY);
        const recent = fake.supervisor.getState().recentLog;
        expect(recent).toHaveLength(40);
        const recentText = recent.join("\n");
        expect(recentText).toContain("[redacted]");
        expect(recentText).not.toContain(LLM_SECRET);
        expect(recentText).not.toContain(SHARED_SECRET);
        expect(recentText).not.toContain(BEARER_TOKEN);
        expect(recentText).not.toContain(API_KEY);
        await fake.supervisor.stop();
    });
});
