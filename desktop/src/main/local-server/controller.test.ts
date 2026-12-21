import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, describe, expect, it } from "vitest";
import type { LocalStepOutcome, ProvisionStepId } from "../../shared/bridge.js";
import type { LocalSettings, ServerKind, Settings } from "../settings-store.js";
import { emptySettings } from "../settings-store.js";
import { renderPophToml } from "./config-file.js";
import {
    LocalServerController,
    parseLocalSettingsUpdate,
    type LocalControllerOptions,
    type LocalSettingsStore,
    type SupervisorLike,
} from "./controller.js";
import { buildServerPaths, type ServerPaths } from "./paths.js";
import { parseConfigFacts, readLocalServerState, writeLocalServerState } from "./provisioner.js";
import { loadSecrets, saveSecrets } from "./secrets.js";
import type { SupervisorOptions, SupervisorState } from "./supervisor.js";
import { DEFAULT_LLM_KEY_ENV, PROVISION_STEP_IDS, type LocalServerState } from "./types.js";

const FAKE_POPH = fileURLToPath(new URL("./__fixtures__/fake-poph.mjs", import.meta.url));

const API_KEY = "sk-controller-secret-123456";

const roots: string[] = [];

afterEach(() => {
    for (const root of roots.splice(0)) {
        rmSync(root, { recursive: true, force: true });
    }
});

function makePaths(): { root: string; paths: ServerPaths } {
    const root = mkdtempSync(join(tmpdir(), "poph-controller-"));
    roots.push(root);
    const paths = buildServerPaths(join(root, "server"), process.platform);
    mkdirSync(paths.serverDir, { recursive: true, mode: 0o700 });
    mkdirSync(paths.dataDir, { recursive: true, mode: 0o700 });
    mkdirSync(paths.logsDir, { recursive: true, mode: 0o700 });
    return { root, paths };
}

class FakeStore implements LocalSettingsStore {
    settings: Settings = emptySettings();
    writeFailure = false;
    localWrites: LocalSettings[] = [];

    load(): Settings {
        return this.settings;
    }

    get(): Settings {
        return this.settings;
    }

    setLocalSettings(local: LocalSettings): Settings {
        if (this.writeFailure) {
            throw new Error("write failed");
        }
        this.localWrites.push(local);
        this.settings = { ...this.settings, local };
        return this.settings;
    }

    setServerKind(serverKind: ServerKind): Settings {
        if (this.writeFailure) {
            throw new Error("write failed");
        }
        this.settings = {
            ...this.settings,
            server: serverKind === "local" ? null : this.settings.server,
            serverKind,
        };
        return this.settings;
    }
}

type CapturedSupervisor = {
    options: SupervisorOptions;
    supervisor: FakeSupervisor;
};

class FakeSupervisor implements SupervisorLike {
    state: SupervisorState;
    startCalls = 0;
    stopCalls = 0;
    stopForQuitCalls = 0;
    startError: Error | null = null;
    private readonly listeners = new Set<(state: SupervisorState) => void>();

    constructor(options: SupervisorOptions) {
        this.state = {
            status: "stopped",
            port: options.port,
            version: "0.3.0",
            lastError: null,
            updatedAt: null,
            completedSteps: [],
            errorCode: null,
            recentLog: [],
        };
    }

    getState(): SupervisorState {
        return { ...this.state, completedSteps: [...this.state.completedSteps], recentLog: [...this.state.recentLog] };
    }

    async start(): Promise<SupervisorState> {
        await Promise.resolve();
        this.startCalls += 1;
        if (this.startError !== null) {
            throw this.startError;
        }
        this.state = { ...this.state, status: "running", lastError: null };
        this.emit();
        return this.getState();
    }

    async stop(): Promise<SupervisorState> {
        this.stopCalls += 1;
        this.state = { ...this.state, status: "stopped" };
        this.emit();
        return this.getState();
    }

    async stopForQuit(): Promise<SupervisorState> {
        this.stopForQuitCalls += 1;
        this.state = { ...this.state, status: "stopped" };
        this.emit();
        return this.getState();
    }

    onStateChange(listener: (state: SupervisorState) => void): () => void {
        this.listeners.add(listener);
        return () => {
            this.listeners.delete(listener);
        };
    }

    private emit(): void {
        for (const listener of this.listeners) {
            listener(this.getState());
        }
    }
}

function createHarness(options: Partial<LocalControllerOptions> & { root?: string } = {}) {
    const made = makePaths();
    const paths = options.paths ?? made.paths;
    const store = new FakeStore();
    const captured: CapturedSupervisor[] = [];
    const provisionCalls: Array<{ step: ProvisionStepId; options: Parameters<NonNullable<LocalControllerOptions["provisionStep"]>>[1] }> = [];
    const baseOptions: LocalControllerOptions = {
        paths,
        store,
        platform: process.platform,
        parentEnv: {
            PATH: process.env["PATH"] ?? "/usr/bin:/bin",
            HOME: join(made.root, "home"),
            TMPDIR: join(made.root, "tmp"),
            LANG: "C.UTF-8",
            NODE_OPTIONS: "--inspect",
            ELECTRON_RUN_AS_NODE: "1",
        },
        safeStorage: null,
        resolveBinary: () => ({ ok: true, path: FAKE_POPH }),
        createSupervisor: (supervisorOptions) => {
            const supervisor = new FakeSupervisor(supervisorOptions);
            captured.push({ options: supervisorOptions, supervisor });
            return supervisor;
        },
        provisionStep: async (step, provisionOptions) => {
            provisionCalls.push({ step, options: provisionOptions });
            const state = readLocalServerState(paths.statePath);
            const next: LocalServerState = {
                ...state,
                completedSteps: state.completedSteps.includes(step)
                    ? state.completedSteps
                    : [...state.completedSteps, step],
                updatedAt: "2026-12-20T00:00:00.000Z",
            };
            writeLocalServerState(paths.statePath, next);
            return { step, ok: true, skipped: false, cancelled: false, output: "ok", error: null, state: next };
        },
        openPath: () => "",
        ...options,
    };
    const controller = new LocalServerController(baseOptions);
    return { root: made.root, paths, store, captured, provisionCalls, controller, baseOptions };
}

function writeConfig(paths: ServerPaths, port = 7480, llm = false, locale = "en-US"): void {
    writeFileSync(
        paths.configPath,
        renderPophToml({
            port,
            dataDirectory: paths.dataDir,
            defaultLocale: locale,
            llm: llm ? { urlBase: "https://llm.example.test/v1", model: "model-a" } : null,
        }),
        { mode: 0o600 },
    );
}

function writeSecrets(paths: ServerPaths, adminToken: string | null = null, llmKey: string | null = null): void {
    const seeded = saveSecrets(
        paths.secretsPath,
        {
            cipherKey: Buffer.alloc(32, 7).toString("base64"),
            llmKey,
            adminToken,
        },
        { safeStorage: null },
    );
    expect(seeded.ok).toBe(true);
}

function freePort(): Promise<number> {
    return new Promise((resolvePromise, reject) => {
        const server = createServer();
        server.once("error", reject);
        server.listen(0, "127.0.0.1", () => {
            const address = server.address();
            if (address === null || typeof address === "string") {
                server.close();
                reject(new Error("no port"));
                return;
            }
            const port = address.port;
            server.close((error) => {
                if (error) {
                    reject(error);
                    return;
                }
                resolvePromise(port);
            });
        });
    });
}

function outcome(step: ProvisionStepId, state: LocalServerState): LocalStepOutcome {
    return { step, ok: false, skipped: false, cancelled: false, output: "", error: null, state };
}

function pendingStep() {
    let resolveStep: (value: LocalStepOutcome) => void = () => undefined;
    const promise = new Promise<LocalStepOutcome>((resolve) => {
        resolveStep = resolve;
    });
    return { promise, resolve: resolveStep };
}

describe("LocalServerController state and settings", () => {
    it("loads persisted state, config facts and local preferences", () => {
        const made = makePaths();
        writeConfig(made.paths, 7482, true, "pt-BR");
        writeLocalServerState(made.paths.statePath, {
            status: "stopped",
            port: 7482,
            version: "0.3.0",
            lastError: null,
            updatedAt: "2026-12-20T00:00:00.000Z",
            completedSteps: ["check", "config"],
        });
        writeSecrets(made.paths, "poph_gt_saved", API_KEY);
        const store = new FakeStore();
        store.settings = { ...emptySettings(), local: { startAtLogin: true, keepRunning: true } };
        const controller = new LocalServerController({
            paths: made.paths,
            store,
            platform: process.platform,
            safeStorage: null,
            resolveBinary: () => ({ ok: true, path: FAKE_POPH }),
            createSupervisor: () => {
                throw new Error("unused");
            },
        });
        expect(controller.getState()).toEqual({
            status: "stopped",
            port: 7482,
            version: "0.3.0",
            lastError: null,
            updatedAt: "2026-12-20T00:00:00.000Z",
            completedSteps: ["check", "config"],
        });
        expect(controller.getSettings()).toEqual({
            startAtLogin: true,
            keepRunning: true,
            setup: {
                organizationName: null,
                departmentName: null,
                defaultLocale: "pt-BR",
                llmUrlBase: "https://llm.example.test/v1",
                llmModel: "model-a",
                installModel: true,
                hasLlmKey: true,
            },
        });
        expect(controller.localOrigin()).toBe("http://127.0.0.1:7482");
        expect(controller.configured()).toBe(false);
        expect(controller.revealToken()).toEqual({ ok: true, token: "poph_gt_saved" });
    });

    it("reports configured only with every step, the config file and an admin token", () => {
        const made = makePaths();
        const options = () => ({
            paths: made.paths,
            resolveBinary: () => ({ ok: true as const, path: FAKE_POPH }),
        });
        expect(createHarness(options()).controller.configured()).toBe(false);
        writeLocalServerState(made.paths.statePath, {
            status: "stopped",
            port: 7480,
            version: "0.3.0",
            lastError: null,
            updatedAt: null,
            completedSteps: [...PROVISION_STEP_IDS],
        });
        expect(createHarness(options()).controller.configured()).toBe(false);
        writeConfig(made.paths);
        expect(createHarness(options()).controller.configured()).toBe(false);
        writeSecrets(made.paths, null);
        expect(createHarness(options()).controller.configured()).toBe(false);
        writeSecrets(made.paths, "poph_gt_admin");
        expect(createHarness(options()).controller.configured()).toBe(true);
    });

    it("returns defensive copies of the state", () => {
        const { controller } = createHarness();
        const first = controller.getState();
        first.completedSteps.push("check");
        expect(controller.getState().completedSteps).toEqual([]);
    });

    it("validates settings shapes at the parser and semantics at the controller", () => {
        const { controller, store, paths } = createHarness();
        expect(parseLocalSettingsUpdate(null)).toBeNull();
        expect(parseLocalSettingsUpdate([])).toBeNull();
        expect(parseLocalSettingsUpdate({ unknown: true })).toBeNull();
        expect(parseLocalSettingsUpdate({ startAtLogin: "yes" })).toBeNull();
        expect(parseLocalSettingsUpdate({ setup: null })).toBeNull();
        expect(parseLocalSettingsUpdate({ setup: { unknown: 1 } })).toBeNull();
        expect(parseLocalSettingsUpdate({ setup: { llmApiKey: 5 } })).toBeNull();
        for (const update of [
            { setup: { defaultLocale: "fr-FR" } },
            { setup: { llmUrlBase: "ftp://llm.example/v1" } },
            { setup: { llmUrlBase: "https://user:pass@llm.example/v1" } },
            { setup: { llmUrlBase: "https://llm.example/v1?x=1" } },
            { setup: { llmUrlBase: "not a url" } },
        ]) {
            expect(controller.setSettings(update)).toEqual({ ok: false, code: "invalid_settings" });
        }
        expect(store.localWrites).toEqual([]);
        expect(existsSync(paths.secretsPath)).toBe(false);
    });

    it("updates preferences and setup inputs and stores the API key only in secrets", () => {
        const { controller, store, paths } = createHarness();
        const result = controller.setSettings({
            startAtLogin: true,
            keepRunning: true,
            setup: {
                organizationName: "  Acme Support  ",
                departmentName: "Support",
                defaultLocale: "pt-BR",
                llmUrlBase: " https://llm.example.test/v1 ",
                llmModel: " model-a ",
                installModel: false,
                llmApiKey: API_KEY,
            },
        });
        expect(result).toEqual({
            ok: true,
            settings: {
                startAtLogin: true,
                keepRunning: true,
                setup: {
                    organizationName: "Acme Support",
                    departmentName: "Support",
                    defaultLocale: "pt-BR",
                    llmUrlBase: "https://llm.example.test/v1",
                    llmModel: "model-a",
                    installModel: false,
                    hasLlmKey: true,
                },
            },
        });
        expect(store.localWrites).toEqual([{ startAtLogin: true, keepRunning: true }]);
        expect(JSON.stringify(store.settings)).not.toContain(API_KEY);
        const loaded = loadSecrets(paths.secretsPath, { safeStorage: null });
        expect(loaded.ok).toBe(true);
        if (loaded.ok) {
            expect(loaded.record.llmKey).toBe(API_KEY);
        }
        const secretsText = readFileSync(paths.secretsPath, "utf8");
        expect(Buffer.from(JSON.parse(secretsText).payload, "base64").toString("utf8")).toContain(API_KEY);
        expect(controller.getSettings().setup.hasLlmKey).toBe(true);
        const cleared = controller.setSettings({ setup: { llmApiKey: null } });
        expect(cleared).toEqual(
            expect.objectContaining({
                ok: true,
                settings: expect.objectContaining({
                    setup: expect.objectContaining({ hasLlmKey: false }),
                }),
            }),
        );
        const afterClear = loadSecrets(paths.secretsPath, { safeStorage: null });
        expect(afterClear.ok && afterClear.record.llmKey).toBeNull();
    });

    it("reports write_failed when the settings store fails", () => {
        const { controller, store } = createHarness();
        store.writeFailure = true;
        expect(controller.setSettings({ startAtLogin: true })).toEqual({ ok: false, code: "write_failed" });
        expect(controller.getSettings().startAtLogin).toBe(false);
    });

    it("notifies only when startAtLogin actually changes", () => {
        const seen: boolean[] = [];
        const { controller } = createHarness({
            onStartAtLoginChange: (enabled) => seen.push(enabled),
        });
        expect(controller.setSettings({ startAtLogin: false }).ok).toBe(true);
        expect(seen).toEqual([]);
        expect(controller.setSettings({ keepRunning: true }).ok).toBe(true);
        expect(seen).toEqual([]);
        expect(controller.setSettings({ startAtLogin: true }).ok).toBe(true);
        expect(seen).toEqual([true]);
        expect(controller.setSettings({ startAtLogin: true }).ok).toBe(true);
        expect(seen).toEqual([true]);
        expect(controller.setSettings({ startAtLogin: false }).ok).toBe(true);
        expect(seen).toEqual([true, false]);
    });

    it("does not notify startAtLogin when the settings write fails", () => {
        const seen: boolean[] = [];
        const { controller, store } = createHarness({
            onStartAtLoginChange: (enabled) => seen.push(enabled),
        });
        store.writeFailure = true;
        expect(controller.setSettings({ startAtLogin: true })).toEqual({ ok: false, code: "write_failed" });
        expect(seen).toEqual([]);
    });

    it("reports secrets_unavailable when the secrets file cannot be written", () => {
        const { controller, paths } = createHarness();
        mkdirSync(paths.secretsPath, { recursive: true });
        expect(controller.setSettings({ setup: { llmApiKey: API_KEY } })).toEqual({
            ok: false,
            code: "secrets_unavailable",
        });
    });

    it("reveals a token only when the secrets file has one", () => {
        const { controller, paths } = createHarness();
        expect(controller.revealToken()).toEqual({ ok: false, code: "secrets_unavailable" });
        writeSecrets(paths, null);
        expect(controller.revealToken()).toEqual({ ok: false, code: "token_unavailable" });
        writeSecrets(paths, "poph_gt_reveal");
        expect(controller.revealToken()).toEqual({ ok: true, token: "poph_gt_reveal" });
    });
});

describe("LocalServerController provisioning", () => {
    it("rejects a step when the server binary cannot be resolved", async () => {
        const { controller, provisionCalls } = createHarness({
            resolveBinary: () => ({ ok: false, message: "missing server binary: poph" }),
        });
        const result = await controller.runStep("check");
        expect(result.ok).toBe(false);
        expect(result.error).toEqual({
            code: "binary_unavailable",
            message: "missing server binary: poph",
            step: "check",
        });
        expect(provisionCalls).toEqual([]);
    });

    it("passes the accumulated setup inputs to each provisioning step", async () => {
        const { controller, provisionCalls, paths, store } = createHarness();
        controller.setSettings({
            setup: {
                organizationName: "Acme Support",
                departmentName: "Sales",
                defaultLocale: "pt-BR",
                llmUrlBase: "https://llm.example.test/v1",
                llmModel: "model-a",
                installModel: false,
                llmApiKey: API_KEY,
            },
        });
        const checked = await controller.check();
        expect(checked.ok).toBe(true);
        expect(checked.state.completedSteps).toEqual(["check"]);
        const call = provisionCalls[0]!;
        expect(call.step).toBe("check");
        expect(call.options.paths).toEqual(paths);
        expect(call.options.pophBinary).toBe(FAKE_POPH);
        expect(call.options.port).toBeNull();
        expect(call.options.organization).toEqual({ name: "Acme Support", departmentName: "Sales" });
        expect(call.options.llm).toEqual({ urlBase: "https://llm.example.test/v1", model: "model-a" });
        expect(call.options.defaultLocale).toBe("pt-BR");
        expect(call.options.skipModel).toBe(true);
        expect(call.options.signal).toBeInstanceOf(AbortSignal);
        expect(call.options.safeStorage).toBeNull();
        expect(call.options.parentEnv).toBeDefined();
        expect(store.settings.server).toBeNull();
        expect(controller.getState().completedSteps).toEqual(["check"]);
    });

    it("uses safe defaults when no setup inputs were provided", async () => {
        const { controller, provisionCalls } = createHarness();
        await controller.runStep("check");
        const call = provisionCalls[0]!;
        expect(call.options.organization).toBeNull();
        expect(call.options.llm).toBeNull();
        expect(call.options.defaultLocale).toBe("en-US");
        expect(call.options.skipModel).toBe(false);
    });

    it("refuses a second step while one is running and allows another after it settles", async () => {
        const pending = pendingStep();
        const { controller, paths } = createHarness({
            provisionStep: () => pending.promise,
        });
        const first = controller.runStep("migrate");
        const state = readLocalServerState(paths.statePath);
        const second = await controller.runStep("check");
        expect(second.ok).toBe(false);
        expect(second.error?.code).toBe("busy");
        pending.resolve({ ...outcome("migrate", state), ok: true, output: "done" });
        await expect(first).resolves.toEqual(
            expect.objectContaining({
                ok: true,
                output: "done",
            }),
        );
    });

    it("cancels the active step through its abort signal", async () => {
        const holder: { signal: AbortSignal | null } = { signal: null };
        const { controller, paths } = createHarness({
            provisionStep: (step, options) => {
                holder.signal = options.signal ?? null;
                return new Promise((resolve) => {
                    options.signal?.addEventListener("abort", () => {
                        resolve({
                            step,
                            ok: false,
                            skipped: false,
                            cancelled: true,
                            output: "",
                            error: { code: "cancelled", message: "provisioning cancelled", step },
                            state: readLocalServerState(paths.statePath),
                        });
                    });
                });
            },
        });
        const running = controller.runStep("model");
        expect(holder.signal?.aborted).toBe(false);
        controller.cancel();
        expect(holder.signal?.aborted).toBe(true);
        await expect(running).resolves.toEqual(
            expect.objectContaining({
                ok: false,
                cancelled: true,
            }),
        );
        controller.cancel();
    });

    it("turns an unexpected provisioner failure into an error outcome without leaking secrets", async () => {
        const { controller, paths } = createHarness({
            provisionStep: async () => {
                throw new Error("boom");
            },
        });
        const result = await controller.runStep("config");
        expect(result.ok).toBe(false);
        expect(result.error).toEqual({ code: "unexpected_error", message: "boom", step: "config" });
        expect(result.state).toEqual(readLocalServerState(paths.statePath));
    });

    it("runs the real provisioner steps end to end against the fake poph", async () => {
        const made = makePaths();
        const port = await freePort();
        writeLocalServerState(made.paths.statePath, {
            status: "stopped",
            port,
            version: null,
            lastError: null,
            updatedAt: null,
            completedSteps: [],
        });
        const store = new FakeStore();
        store.settings = { ...emptySettings(), server: null, serverKind: null };
        const controller = new LocalServerController({
            paths: made.paths,
            store,
            platform: process.platform,
            parentEnv: {
                PATH: process.env["PATH"] ?? "/usr/bin:/bin",
                HOME: join(made.root, "home"),
                TMPDIR: join(made.root, "tmp"),
                LANG: "C.UTF-8",
            },
            safeStorage: null,
            resolveBinary: () => ({ ok: true, path: FAKE_POPH }),
            createSupervisor: () => {
                throw new Error("unused");
            },
        });
        expect(
            controller.setSettings({
                setup: {
                    organizationName: "Acme Support",
                    departmentName: "Support",
                    defaultLocale: "en-US",
                    llmUrlBase: "https://llm.example.test/v1",
                    llmModel: "model-a",
                    installModel: false,
                    llmApiKey: API_KEY,
                },
            }).ok,
        ).toBe(true);
        const steps: ProvisionStepId[] = ["check", "config", "migrate", "model", "token", "organization"];
        for (const step of steps) {
            const result = await controller.runStep(step);
            expect(result, step).toEqual(expect.objectContaining({ ok: true }));
            expect(result.output, step).not.toContain(API_KEY);
            expect(JSON.stringify(result), step).not.toContain(API_KEY);
        }
        const state = controller.getState();
        expect(state.completedSteps).toEqual([...PROVISION_STEP_IDS]);
        expect(state.port).toBe(port);
        expect(state.version).toBe("0.3.0");
        expect(controller.configured()).toBe(true);
        const configText = readFileSync(made.paths.configPath, "utf8");
        expect(configText).toContain('url_base = "https://llm.example.test/v1"');
        expect(configText).toContain('model = "model-a"');
        expect(configText).toContain('default_locale = "en-US"');
        expect(configText).not.toContain(API_KEY);
        const facts = parseConfigFacts(configText);
        expect(facts.tokenHash?.startsWith("$argon2id$")).toBe(true);
        const stateText = readFileSync(made.paths.statePath, "utf8");
        expect(stateText).not.toContain(API_KEY);
        expect(JSON.stringify(store.settings)).not.toContain(API_KEY);
        const loaded = loadSecrets(made.paths.secretsPath, { safeStorage: null });
        expect(loaded.ok).toBe(true);
        if (loaded.ok) {
            expect(loaded.record.llmKey).toBe(API_KEY);
            expect(loaded.record.adminToken?.startsWith("poph_gt_")).toBe(true);
        }
        const revealed = controller.revealToken();
        expect(revealed.ok).toBe(true);
        expect(statSync(made.paths.configPath).mode & 0o777).toBe(0o600);
    });
});

describe("LocalServerController lifecycle", () => {
    it("fails clearly when starting without a configuration", async () => {
        const { controller, captured } = createHarness();
        const state = await controller.start();
        expect(state.status).toBe("failed");
        expect(state.lastError).toBe("the local server is not configured");
        expect(captured).toEqual([]);
        expect(controller.isActive()).toBe(false);
        expect(controller.managedOrigin()).toBeNull();
    });

    it("fails clearly when the binary is missing or secrets cannot be loaded", async () => {
        const missing = createHarness({
            resolveBinary: () => ({ ok: false, message: "missing server binary: poph" }),
        });
        writeConfig(missing.paths);
        writeSecrets(missing.paths);
        expect((await missing.controller.start()).lastError).toBe("missing server binary: poph");

        const noSecrets = createHarness();
        writeConfig(noSecrets.paths);
        const state = await noSecrets.controller.start();
        expect(state.status).toBe("failed");
        expect(state.lastError).toBe("secrets.bin does not exist");
        expect(noSecrets.captured).toEqual([]);
    });

    it("starts, stops, restarts and builds a minimal child environment", async () => {
        const { controller, captured, paths, store } = createHarness();
        writeConfig(paths, 7480);
        writeSecrets(paths, "poph_gt_token", API_KEY);
        const started = await controller.start();
        expect(started.status).toBe("running");
        expect(started.port).toBe(7480);
        expect(captured).toHaveLength(1);
        const supervisor = captured[0]!;
        expect(supervisor.options).toEqual(
            expect.objectContaining({
                binaryPath: FAKE_POPH,
                configPath: paths.configPath,
                serverDir: paths.serverDir,
                port: 7480,
                statePath: paths.statePath,
                logPath: paths.logPath,
                platform: process.platform,
            }),
        );
        const env = supervisor.options.env();
        expect(env["POPH_CIPHER_KEY"]).toBe(Buffer.alloc(32, 7).toString("base64"));
        expect(env[DEFAULT_LLM_KEY_ENV]).toBe(API_KEY);
        expect(env["NODE_OPTIONS"]).toBeUndefined();
        expect(env["ELECTRON_RUN_AS_NODE"]).toBeUndefined();
        expect(controller.isActive()).toBe(true);
        expect(controller.managedOrigin()).toBe("http://127.0.0.1:7480");
        expect(controller.managedSession()).toBeNull();
        store.settings = { ...store.settings, serverKind: "local" };
        expect(controller.managedSession()).toEqual({
            origin: "http://127.0.0.1:7480",
            token: "poph_gt_token",
        });

        const stopped = await controller.stop();
        expect(stopped.status).toBe("stopped");
        expect(supervisor.supervisor.stopCalls).toBe(1);
        expect(controller.isActive()).toBe(false);

        const restarted = await controller.restart();
        expect(restarted.status).toBe("running");
        expect(supervisor.supervisor.startCalls).toBe(2);
        expect(supervisor.supervisor.stopCalls).toBe(2);

        await controller.stopForQuit();
        expect(supervisor.supervisor.stopForQuitCalls).toBe(1);
    });

    it("reuses the supervisor while the configuration is unchanged and replaces it when the port changes", async () => {
        const { controller, captured, paths } = createHarness();
        writeConfig(paths, 7480);
        writeSecrets(paths, "poph_gt_token");
        await controller.start();
        await controller.start();
        expect(captured).toHaveLength(1);
        await controller.stop();
        writeConfig(paths, 7481);
        await controller.start();
        expect(captured).toHaveLength(2);
        expect(captured[1]!.options.port).toBe(7481);
    });

    it("surfaces a supervisor start failure as a failed state", async () => {
        const { controller, captured, paths } = createHarness();
        writeConfig(paths);
        writeSecrets(paths, "poph_gt_token");
        const pending = controller.start();
        const supervisor = captured[0]!.supervisor;
        supervisor.startError = new Error("spawn failed");
        const state = await pending;
        expect(state.status).toBe("failed");
        expect(state.lastError).toBe("spawn failed");
    });

    it("does not return a managed session for remote servers or missing tokens", async () => {
        const { controller, paths, store } = createHarness();
        writeConfig(paths, 7480);
        writeSecrets(paths, "poph_gt_token");
        await controller.start();
        store.settings = { ...store.settings, serverKind: "remote" };
        expect(controller.managedSession()).toBeNull();
        store.settings = { ...store.settings, serverKind: "local" };
        writeSecrets(paths, null);
        expect(controller.managedSession()).toBeNull();
        await controller.stop();
        writeSecrets(paths, "poph_gt_token");
        expect(controller.managedSession()).toBeNull();
    });

    it("returns stopped when stopping before a supervisor exists", async () => {
        const { controller } = createHarness();
        const state = await controller.stop();
        expect(state.status).toBe("stopped");
        await controller.stopForQuit();
    });

    it("does not leak the token or llm key through state, origins or settings", async () => {
        const { controller, paths } = createHarness();
        writeConfig(paths, 7480);
        writeSecrets(paths, "poph_gt_secret_value", API_KEY);
        await controller.start();
        const surface = [
            JSON.stringify(controller.getState()),
            JSON.stringify(controller.getSettings()),
            JSON.stringify(controller.localOrigin()),
            JSON.stringify(controller.managedSession()),
        ].join("\n");
        expect(surface).not.toContain(API_KEY);
        expect(surface).not.toContain("poph_gt_secret_value");
    });
});

describe("LocalServerController folders", () => {
    it("opens the data and logs folders, creating them when needed", async () => {
        const opened: string[] = [];
        const { controller, paths } = createHarness({
            openPath: (folder) => {
                opened.push(folder);
                return "";
            },
        });
        rmSync(paths.dataDir, { recursive: true, force: true });
        rmSync(paths.logsDir, { recursive: true, force: true });
        await expect(controller.openFolder("data")).resolves.toEqual({ ok: true });
        expect(existsSync(paths.dataDir)).toBe(true);
        await expect(controller.openFolder("logs")).resolves.toEqual({ ok: true });
        expect(existsSync(paths.logsDir)).toBe(true);
        expect(opened).toEqual([paths.dataDir, paths.logsDir]);
    });

    it("reports open_failed when the opener returns an error or throws", async () => {
        const returned = createHarness({ openPath: () => "no handler" });
        await expect(returned.controller.openFolder("data")).resolves.toEqual({ ok: false, code: "open_failed" });
        const thrown = createHarness({
            openPath: () => {
                throw new Error("boom");
            },
        });
        await expect(thrown.controller.openFolder("logs")).resolves.toEqual({ ok: false, code: "open_failed" });
    });
});

describe("LocalServerController LLM connection test", () => {
    it("probes GET {urlBase}/models and reports the elapsed time without exposing the key", async () => {
        const seen: Array<{ url: string; headers: Record<string, string> | undefined }> = [];
        const { controller } = createHarness({
            fetch: async (input, init) => {
                seen.push({ url: input, headers: init?.headers });
                return { status: 200, text: async () => JSON.stringify({ data: [{ id: "a" }, { id: "b" }] }) };
            },
        });
        const result = await controller.testLlm({
            urlBase: " https://api.example.test/v1/ ",
            model: "gpt-4.1-mini",
            apiKey: API_KEY,
        });
        expect(result.ok).toBe(true);
        if (result.ok) {
            expect(result.status).toBe(200);
            expect(result.modelCount).toBe(2);
            expect(typeof result.ms).toBe("number");
            expect(result.ms).toBeGreaterThanOrEqual(0);
        }
        expect(seen).toEqual([
            {
                url: "https://api.example.test/v1/models",
                headers: { Accept: "application/json", Authorization: `Bearer ${API_KEY}` },
            },
        ]);
        expect(JSON.stringify(result)).not.toContain(API_KEY);
    });

    it("omits the authorization header when the key is empty", async () => {
        let headers: Record<string, string> | undefined;
        const { controller } = createHarness({
            fetch: async (_input, init) => {
                headers = init?.headers;
                return { status: 200, text: async () => "{}" };
            },
        });
        const result = await controller.testLlm({
            urlBase: "http://127.0.0.1:7480/v1",
            model: "model-a",
            apiKey: "   ",
        });
        expect(result.ok).toBe(true);
        if (result.ok) {
            expect(result.modelCount).toBeNull();
        }
        expect(headers).toEqual({ Accept: "application/json" });
    });

    it("returns typed failures without leaking the key", async () => {
        const http = createHarness({
            fetch: async () => ({ status: 401, text: async () => "denied" }),
        });
        const rejected = await http.controller.testLlm({
            urlBase: "https://api.example.test/v1",
            model: "model-a",
            apiKey: API_KEY,
        });
        expect(rejected).toEqual({ ok: false, code: "http_error", status: 401 });
        expect(JSON.stringify(rejected)).not.toContain(API_KEY);

        const unreachable = createHarness({
            fetch: async () => {
                throw new Error(`connect failed for ${API_KEY}`);
            },
        });
        const failed = await unreachable.controller.testLlm({
            urlBase: "https://api.example.test/v1",
            model: "model-a",
            apiKey: API_KEY,
        });
        expect(failed).toEqual({ ok: false, code: "unreachable" });
        expect(JSON.stringify(failed)).not.toContain(API_KEY);
    });

    it("rejects malformed provider addresses before fetching", async () => {
        let calls = 0;
        const { controller } = createHarness({
            fetch: async () => {
                calls += 1;
                return { status: 200, text: async () => "{}" };
            },
        });
        for (const urlBase of ["", "not-a-url", "ftp://host/v1", "https://user:pass@host/v1"]) {
            await expect(controller.testLlm({ urlBase, model: "model-a" })).resolves.toEqual({
                ok: false,
                code: "invalid_url",
            });
        }
        expect(calls).toBe(0);
    });
});
