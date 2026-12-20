import { existsSync, mkdirSync, readFileSync } from "node:fs";
import type {
    LocalFolderKind,
    LocalLlmTestInput,
    LocalLlmTestResult,
    LocalOpenFolderResult,
    LocalSettingsSetResult,
    LocalSettingsSnapshot,
    LocalSettingsUpdate,
    LocalSetupUpdate,
    LocalStepOutcome,
    LocalTokenResult,
    ProvisionStepId,
} from "../../shared/bridge.js";
import type { Settings, ServerKind, LocalSettings } from "../settings-store.js";
import { buildChildEnv } from "./child-env.js";
import { resolveServerBinaries } from "./binaries.js";
import type { ServerPaths } from "./paths.js";
import {
    parseConfigFacts,
    readLocalServerState,
    runProvisionStep,
    testLlmConnection,
    writeLocalServerState,
} from "./provisioner.js";
import type { ProvisionOptions } from "./provisioner.js";
import { loadSecrets, ensureSecrets, updateSecrets, type SafeStorageAdapter } from "./secrets.js";
import type { FetchLike, SupervisorOptions, SupervisorState } from "./supervisor.js";
import { createLocalServerSupervisor } from "./supervisor.js";
import {
    DEFAULT_LLM_KEY_ENV,
    PROVISION_STEP_IDS,
    emptyLocalServerState,
    type LocalServerState,
} from "./types.js";

export const MAX_ORGANIZATION_NAME = 200;
export const MAX_DEPARTMENT_NAME = 200;
export const MAX_LLM_MODEL = 256;
export const MAX_LLM_URL = 2048;
export const MAX_LLM_KEY = 8192;
export const MAX_LOCALE = 16;

export interface LocalSettingsStore {
    load(): Settings;
    get(): Settings;
    setLocalSettings(local: LocalSettings): Settings;
    setServerKind(serverKind: ServerKind): Settings;
}

export interface SupervisorLike {
    getState(): SupervisorState;
    start(): Promise<SupervisorState>;
    stop(): Promise<SupervisorState>;
    stopForQuit(): Promise<SupervisorState>;
    onStateChange(listener: (state: SupervisorState) => void): () => void;
}

export type BinaryResolution = { ok: true; path: string } | { ok: false; message: string };

export type LocalControllerOptions = {
    paths: ServerPaths;
    store: LocalSettingsStore;
    platform?: NodeJS.Platform;
    parentEnv?: Readonly<Record<string, string | undefined>>;
    safeStorage?: SafeStorageAdapter | null;
    resolveBinary?: () => BinaryResolution;
    isPackaged?: boolean;
    resourcesPath?: string | null;
    devBinaryDir?: string | null;
    fetch?: FetchLike;
    openPath?: (path: string) => Promise<string | void> | string | void;
    provisionStep?: (step: ProvisionStepId, options: ProvisionOptions) => Promise<LocalStepOutcome>;
    createSupervisor?: (options: SupervisorOptions) => SupervisorLike;
    readState?: (statePath: string) => LocalServerState;
    defaultLocale?: string;
    now?: () => string;
    onStartAtLoginChange?: (enabled: boolean) => void;
};

type SetupState = {
    organizationName: string | null;
    departmentName: string | null;
    defaultLocale: string | null;
    llmUrlBase: string | null;
    llmModel: string | null;
    installModel: boolean;
};

type ConfigSetup = {
    port: number | null;
    llmUrlBase: string | null;
    llmModel: string | null;
    defaultLocale: string | null;
};

const SETTINGS_KEYS = ["startAtLogin", "keepRunning", "setup"] as const;

const SETUP_KEYS = [
    "organizationName",
    "departmentName",
    "defaultLocale",
    "llmUrlBase",
    "llmModel",
    "installModel",
    "llmApiKey",
] as const;

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

function hasOnlyKeys(record: Record<string, unknown>, allowed: readonly string[]): boolean {
    for (const key of Object.keys(record)) {
        if (!allowed.includes(key)) {
            return false;
        }
    }
    return true;
}

function optionalText(value: unknown, maxLength: number): string | null | undefined {
    if (value === undefined) {
        return undefined;
    }
    if (value === null) {
        return null;
    }
    if (typeof value !== "string" || value.length > maxLength || value.includes("\0")) {
        return undefined;
    }
    return value;
}

function parseSetupUpdate(input: unknown): LocalSetupUpdate | null {
    if (!isRecord(input) || !hasOnlyKeys(input, SETUP_KEYS)) {
        return null;
    }
    const update: LocalSetupUpdate = {};
    const organizationName = optionalText(input["organizationName"], MAX_ORGANIZATION_NAME);
    if (organizationName === undefined && input["organizationName"] !== undefined) {
        return null;
    }
    if (organizationName !== undefined) {
        update.organizationName = organizationName;
    }
    const departmentName = optionalText(input["departmentName"], MAX_DEPARTMENT_NAME);
    if (departmentName === undefined && input["departmentName"] !== undefined) {
        return null;
    }
    if (departmentName !== undefined) {
        update.departmentName = departmentName;
    }
    const defaultLocale = optionalText(input["defaultLocale"], MAX_LOCALE);
    if (defaultLocale === undefined && input["defaultLocale"] !== undefined) {
        return null;
    }
    if (defaultLocale !== undefined) {
        update.defaultLocale = defaultLocale;
    }
    const llmUrlBase = optionalText(input["llmUrlBase"], MAX_LLM_URL);
    if (llmUrlBase === undefined && input["llmUrlBase"] !== undefined) {
        return null;
    }
    if (llmUrlBase !== undefined) {
        update.llmUrlBase = llmUrlBase;
    }
    const llmModel = optionalText(input["llmModel"], MAX_LLM_MODEL);
    if (llmModel === undefined && input["llmModel"] !== undefined) {
        return null;
    }
    if (llmModel !== undefined) {
        update.llmModel = llmModel;
    }
    const llmApiKey = optionalText(input["llmApiKey"], MAX_LLM_KEY);
    if (llmApiKey === undefined && input["llmApiKey"] !== undefined) {
        return null;
    }
    if (llmApiKey !== undefined) {
        update.llmApiKey = llmApiKey;
    }
    if (input["installModel"] !== undefined) {
        if (typeof input["installModel"] !== "boolean") {
            return null;
        }
        update.installModel = input["installModel"];
    }
    return update;
}

export function parseLocalSettingsUpdate(input: unknown): LocalSettingsUpdate | null {
    if (!isRecord(input) || !hasOnlyKeys(input, SETTINGS_KEYS)) {
        return null;
    }
    const update: LocalSettingsUpdate = {};
    if (input["startAtLogin"] !== undefined) {
        if (typeof input["startAtLogin"] !== "boolean") {
            return null;
        }
        update.startAtLogin = input["startAtLogin"];
    }
    if (input["keepRunning"] !== undefined) {
        if (typeof input["keepRunning"] !== "boolean") {
            return null;
        }
        update.keepRunning = input["keepRunning"];
    }
    if (input["setup"] !== undefined) {
        const setup = parseSetupUpdate(input["setup"]);
        if (setup === null) {
            return null;
        }
        update.setup = setup;
    }
    return update;
}

function normalizeText(value: string | null | undefined): string | null | undefined {
    if (value === undefined) {
        return undefined;
    }
    if (value === null) {
        return null;
    }
    const trimmed = value.trim();
    return trimmed === "" ? null : trimmed;
}

function isValidLlmBase(value: string): boolean {
    if (value !== value.trim()) {
        return false;
    }
    let parsed: URL;
    try {
        parsed = new URL(value);
    } catch {
        return false;
    }
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
        return false;
    }
    if (parsed.username !== "" || parsed.password !== "") {
        return false;
    }
    if (parsed.hostname === "") {
        return false;
    }
    if (parsed.search !== "" || parsed.hash !== "") {
        return false;
    }
    return true;
}

function unescapeTomlString(raw: string): string {
    try {
        return JSON.parse(`"${raw}"`) as string;
    } catch {
        return raw;
    }
}

function parseConfigSetup(text: string): ConfigSetup {
    const facts = parseConfigFacts(text);
    let section = "";
    let llmUrlBase: string | null = null;
    let llmModel: string | null = null;
    let defaultLocale: string | null = null;
    for (const line of text.split(/\r?\n/)) {
        const trimmed = line.trim();
        if (trimmed.startsWith("[") && trimmed.endsWith("]")) {
            section = trimmed.slice(1, -1);
            continue;
        }
        const match = /^([A-Za-z_][A-Za-z0-9_]*)\s*=\s*"((?:[^"\\]|\\.)*)"\s*$/.exec(trimmed);
        if (match === null || match[1] === undefined || match[2] === undefined) {
            continue;
        }
        const value = unescapeTomlString(match[2]);
        if (section === "llm" && match[1] === "url_base") {
            llmUrlBase = value === "" ? null : value;
        } else if (section === "llm" && match[1] === "model") {
            llmModel = value === "" ? null : value;
        } else if (section === "ui" && match[1] === "default_locale") {
            defaultLocale = value === "" ? null : value;
        }
    }
    return { port: facts.port, llmUrlBase, llmModel, defaultLocale };
}

function copyState(state: LocalServerState): LocalServerState {
    return { ...state, completedSteps: [...state.completedSteps] };
}

function stripSupervisorState(state: SupervisorState): LocalServerState {
    return {
        status: state.status,
        port: state.port,
        version: state.version,
        lastError: state.lastError,
        updatedAt: state.updatedAt,
        completedSteps: [...state.completedSteps],
    };
}

function errorMessage(error: unknown): string {
    if (error instanceof Error && error.message !== "") {
        return error.message;
    }
    return String(error);
}

export class LocalServerController {
    private readonly paths: ServerPaths;
    private readonly store: LocalSettingsStore;
    private readonly platform: NodeJS.Platform;
    private readonly parentEnv: Readonly<Record<string, string | undefined>>;
    private readonly safeStorage: SafeStorageAdapter | null;
    private readonly now: () => string;
    private readonly readState: (statePath: string) => LocalServerState;
    private readonly provisionStep: (step: ProvisionStepId, options: ProvisionOptions) => Promise<LocalStepOutcome>;
    private readonly createSupervisor: (options: SupervisorOptions) => SupervisorLike;
    private readonly defaultLocale: string;
    private setup: SetupState;
    private cachedState: LocalServerState;
    private supervisor: SupervisorLike | null = null;
    private supervisorKey: string | null = null;
    private activeAbort: AbortController | null = null;

    constructor(private readonly options: LocalControllerOptions) {
        this.paths = options.paths;
        this.store = options.store;
        this.platform = options.platform ?? process.platform;
        this.parentEnv = options.parentEnv ?? process.env;
        this.safeStorage = options.safeStorage ?? null;
        this.now = options.now ?? (() => new Date().toISOString());
        this.readState = options.readState ?? readLocalServerState;
        this.provisionStep = options.provisionStep ?? runProvisionStep;
        this.createSupervisor =
            options.createSupervisor ??
            ((supervisorOptions) => createLocalServerSupervisor(supervisorOptions));
        this.defaultLocale = options.defaultLocale ?? "en-US";
        this.cachedState = this.readState(this.paths.statePath);
        const config = this.readConfigSetup();
        this.setup = {
            organizationName: null,
            departmentName: null,
            defaultLocale: config.defaultLocale,
            llmUrlBase: config.llmUrlBase,
            llmModel: config.llmModel,
            installModel: true,
        };
    }

    private readConfigSetup(): ConfigSetup {
        try {
            return parseConfigSetup(readFileSync(this.paths.configPath, "utf8"));
        } catch {
            return { port: null, llmUrlBase: null, llmModel: null, defaultLocale: null };
        }
    }

    private resolveBinaryPath(): BinaryResolution {
        if (this.options.resolveBinary !== undefined) {
            return this.options.resolveBinary();
        }
        const resolution = resolveServerBinaries({
            platform: this.platform,
            isPackaged: this.options.isPackaged ?? false,
            resourcesPath: this.options.resourcesPath ?? null,
            env: this.parentEnv,
            devBinaryDir: this.options.devBinaryDir ?? null,
        });
        if (!resolution.ok) {
            return { ok: false, message: resolution.message };
        }
        return { ok: true, path: resolution.binaries.poph };
    }

    private persistState(state: LocalServerState): void {
        try {
            writeLocalServerState(this.paths.statePath, state);
        } catch {
            void 0;
        }
    }

    private failLocal(message: string): LocalServerState {
        const state: LocalServerState = {
            ...this.currentState(),
            status: "failed",
            lastError: message,
            updatedAt: this.now(),
        };
        this.cachedState = state;
        this.persistState(state);
        return copyState(state);
    }

    private currentState(): LocalServerState {
        if (this.supervisor !== null) {
            const state = stripSupervisorState(this.supervisor.getState());
            const persisted = this.readState(this.paths.statePath);
            const completedSteps =
                persisted.completedSteps.length > state.completedSteps.length
                    ? [...persisted.completedSteps]
                    : [...state.completedSteps];
            return { ...state, completedSteps };
        }
        return copyState(this.cachedState);
    }

    getState(): LocalServerState {
        return copyState(this.currentState());
    }

    configured(): boolean {
        const state = this.currentState();
        if (!PROVISION_STEP_IDS.every((step) => state.completedSteps.includes(step))) {
            return false;
        }
        if (!existsSync(this.paths.configPath)) {
            return false;
        }
        const loaded = loadSecrets(this.paths.secretsPath, { safeStorage: this.safeStorage });
        return loaded.ok && loaded.record.adminToken !== null;
    }

    private requireBinary(step: ProvisionStepId): { ok: true; path: string } | { ok: false; outcome: LocalStepOutcome } {
        const resolved = this.resolveBinaryPath();
        if (!resolved.ok) {
            return {
                ok: false,
                outcome: {
                    step,
                    ok: false,
                    skipped: false,
                    cancelled: false,
                    output: "",
                    error: { code: "binary_unavailable", message: resolved.message, step },
                    state: this.currentState(),
                },
            };
        }
        return { ok: true, path: resolved.path };
    }

    private buildProvisionOptions(path: string, signal: AbortSignal): ProvisionOptions {
        const organizationName = this.setup.organizationName;
        const departmentName = this.setup.departmentName;
        const organization =
            organizationName === null
                ? null
                : { name: organizationName, departmentName: departmentName ?? undefined };
        const llm =
            this.setup.llmUrlBase !== null && this.setup.llmModel !== null
                ? { urlBase: this.setup.llmUrlBase, model: this.setup.llmModel }
                : null;
        return {
            paths: this.paths,
            pophBinary: path,
            platform: this.platform,
            port: this.currentState().port,
            organization,
            llm,
            defaultLocale: this.setup.defaultLocale ?? this.defaultLocale,
            skipModel: !this.setup.installModel,
            parentEnv: this.parentEnv,
            safeStorage: this.safeStorage,
            signal,
        };
    }

    async runStep(step: ProvisionStepId): Promise<LocalStepOutcome> {
        if (this.activeAbort !== null) {
            return {
                step,
                ok: false,
                skipped: false,
                cancelled: false,
                output: "",
                error: { code: "busy", message: "another provisioning step is already running", step },
                state: this.currentState(),
            };
        }
        const resolved = this.requireBinary(step);
        if (!resolved.ok) {
            return resolved.outcome;
        }
        const abort = new AbortController();
        this.activeAbort = abort;
        try {
            const options = this.buildProvisionOptions(resolved.path, abort.signal);
            const outcome = await this.provisionStep(step, options);
            this.cachedState = copyState(outcome.state);
            if (this.supervisor !== null) {
                this.cachedState = this.currentState();
            }
            return {
                ...outcome,
                state: copyState(this.currentState()),
            };
        } catch (error) {
            const state = this.currentState();
            return {
                step,
                ok: false,
                skipped: false,
                cancelled: abort.signal.aborted,
                output: "",
                error: {
                    code: abort.signal.aborted ? "cancelled" : "unexpected_error",
                    message: errorMessage(error),
                    step,
                },
                state,
            };
        } finally {
            this.activeAbort = null;
        }
    }

    check(): Promise<LocalStepOutcome> {
        return this.runStep("check");
    }

    cancel(): void {
        this.activeAbort?.abort();
    }

    async testLlm(input: LocalLlmTestInput): Promise<LocalLlmTestResult> {
        const urlBase = input.urlBase.trim().replace(/\/+$/, "");
        if (!isValidLlmBase(urlBase)) {
            return { ok: false, code: "invalid_url" };
        }
        const rawKey = input.apiKey ?? null;
        const apiKey = rawKey === null || rawKey.trim() === "" ? null : rawKey;
        const startedAt = Date.now();
        const result = await testLlmConnection({
            urlBase,
            apiKey,
            fetch: this.options.fetch as unknown as typeof fetch | undefined,
        });
        if (!result.ok) {
            return result.status === undefined
                ? { ok: false, code: result.code }
                : { ok: false, code: result.code, status: result.status };
        }
        return {
            ok: true,
            status: result.status,
            modelCount: result.modelCount,
            ms: Math.max(0, Date.now() - startedAt),
        };
    }

    getSettings(): LocalSettingsSnapshot {
        let local: LocalSettings = { startAtLogin: false, keepRunning: false };
        try {
            local = { ...this.store.get().local };
        } catch {
            void 0;
        }
        const loaded = loadSecrets(this.paths.secretsPath, { safeStorage: this.safeStorage });
        return {
            startAtLogin: local.startAtLogin,
            keepRunning: local.keepRunning,
            setup: {
                organizationName: this.setup.organizationName,
                departmentName: this.setup.departmentName,
                defaultLocale: this.setup.defaultLocale,
                llmUrlBase: this.setup.llmUrlBase,
                llmModel: this.setup.llmModel,
                installModel: this.setup.installModel,
                hasLlmKey: loaded.ok && loaded.record.llmKey !== null,
            },
        };
    }

    setSettings(update: LocalSettingsUpdate): LocalSettingsSetResult {
        const parsed = parseLocalSettingsUpdate(update);
        if (parsed === null) {
            return { ok: false, code: "invalid_settings" };
        }
        const setup = parsed.setup ?? {};
        const next: Partial<SetupState> = {};
        const organizationName = normalizeText(setup.organizationName);
        if (organizationName !== undefined) {
            next.organizationName = organizationName;
        }
        const departmentName = normalizeText(setup.departmentName);
        if (departmentName !== undefined) {
            next.departmentName = departmentName;
        }
        const defaultLocale = normalizeText(setup.defaultLocale);
        if (defaultLocale !== undefined) {
            if (defaultLocale !== null && defaultLocale !== "en-US" && defaultLocale !== "pt-BR") {
                return { ok: false, code: "invalid_settings" };
            }
            next.defaultLocale = defaultLocale;
        }
        const llmUrlBase = normalizeText(setup.llmUrlBase);
        if (llmUrlBase !== undefined) {
            if (llmUrlBase !== null && !isValidLlmBase(llmUrlBase)) {
                return { ok: false, code: "invalid_settings" };
            }
            next.llmUrlBase = llmUrlBase;
        }
        const llmModel = normalizeText(setup.llmModel);
        if (llmModel !== undefined) {
            next.llmModel = llmModel;
        }
        if (setup.installModel !== undefined) {
            next.installModel = setup.installModel;
        }
        const apiKey = normalizeText(setup.llmApiKey);
        if (apiKey !== undefined) {
            const ensured = ensureSecrets(this.paths.secretsPath, { safeStorage: this.safeStorage });
            if (!ensured.ok) {
                return { ok: false, code: "secrets_unavailable" };
            }
            const updated = updateSecrets(
                this.paths.secretsPath,
                { llmKey: apiKey },
                { safeStorage: this.safeStorage },
            );
            if (!updated.ok) {
                return { ok: false, code: "secrets_unavailable" };
            }
        }
        let local: LocalSettings = { startAtLogin: false, keepRunning: false };
        try {
            local = { ...this.store.get().local };
        } catch {
            void 0;
        }
        const nextLocal: LocalSettings = {
            startAtLogin: parsed.startAtLogin ?? local.startAtLogin,
            keepRunning: parsed.keepRunning ?? local.keepRunning,
        };
        if (parsed.startAtLogin !== undefined || parsed.keepRunning !== undefined) {
            try {
                this.store.setLocalSettings(nextLocal);
            } catch {
                return { ok: false, code: "write_failed" };
            }
            if (parsed.startAtLogin !== undefined && parsed.startAtLogin !== local.startAtLogin) {
                this.options.onStartAtLoginChange?.(parsed.startAtLogin);
            }
        }
        this.setup = { ...this.setup, ...next };
        return { ok: true, settings: this.getSettings() };
    }

    private buildSupervisorEnv(): Readonly<Record<string, string>> {
        const loaded = loadSecrets(this.paths.secretsPath, { safeStorage: this.safeStorage });
        if (!loaded.ok) {
            throw new Error(loaded.message);
        }
        const llmKey =
            loaded.record.llmKey !== null && loaded.record.llmKey !== ""
                ? { envName: DEFAULT_LLM_KEY_ENV, value: loaded.record.llmKey }
                : null;
        return buildChildEnv({
            parentEnv: this.parentEnv,
            platform: this.platform,
            secrets: { cipherKey: loaded.record.cipherKey, llmKey },
        });
    }

    private ensureSupervisor(binaryPath: string, port: number): SupervisorLike {
        const key = `${binaryPath}\0${this.paths.configPath}\0${port}`;
        if (this.supervisor !== null && this.supervisorKey === key) {
            return this.supervisor;
        }
        const supervisorOptions: SupervisorOptions = {
            binaryPath,
            configPath: this.paths.configPath,
            serverDir: this.paths.serverDir,
            port,
            env: () => this.buildSupervisorEnv(),
            platform: this.platform,
            fetch: this.options.fetch,
            statePath: this.paths.statePath,
            logPath: this.paths.logPath,
            onStateChange: (state) => {
                this.cachedState = stripSupervisorState(state);
            },
        };
        this.supervisor = this.createSupervisor(supervisorOptions);
        this.supervisorKey = key;
        return this.supervisor;
    }

    async start(): Promise<LocalServerState> {
        const config = this.readConfigSetup();
        if (config.port === null) {
            return this.failLocal("the local server is not configured");
        }
        const resolved = this.resolveBinaryPath();
        if (!resolved.ok) {
            return this.failLocal(resolved.message);
        }
        const loaded = loadSecrets(this.paths.secretsPath, { safeStorage: this.safeStorage });
        if (!loaded.ok) {
            return this.failLocal(loaded.message);
        }
        const supervisor = this.ensureSupervisor(resolved.path, config.port);
        try {
            const state = await supervisor.start();
            return copyState(stripSupervisorState(state));
        } catch (error) {
            return this.failLocal(errorMessage(error));
        }
    }

    async stop(): Promise<LocalServerState> {
        if (this.supervisor === null) {
            const state: LocalServerState = { ...this.currentState(), status: "stopped" };
            this.cachedState = state;
            return copyState(state);
        }
        try {
            const state = await this.supervisor.stop();
            return copyState(stripSupervisorState(state));
        } catch (error) {
            return this.failLocal(errorMessage(error));
        }
    }

    async restart(): Promise<LocalServerState> {
        await this.stop();
        return this.start();
    }

    async stopForQuit(): Promise<void> {
        if (this.supervisor === null) {
            return;
        }
        try {
            await this.supervisor.stopForQuit();
        } catch {
            void 0;
        }
    }

    isActive(): boolean {
        if (this.supervisor === null) {
            return false;
        }
        const status = this.supervisor.getState().status;
        return status === "running" || status === "starting" || status === "restarting";
    }

    managedOrigin(): string | null {
        if (this.supervisor === null) {
            return null;
        }
        const state = this.supervisor.getState();
        if (state.status !== "running" || state.port === null || state.port <= 0) {
            return null;
        }
        return `http://127.0.0.1:${state.port}`;
    }

    localOrigin(): string | null {
        const usingSupervisor = this.supervisor !== null;
        const state = this.currentState();
        const port = usingSupervisor ? state.port : state.port ?? this.readConfigSetup().port;
        if (port === null || !Number.isInteger(port) || port <= 0) {
            return null;
        }
        return `http://127.0.0.1:${port}`;
    }

    managedSession(): { origin: string; token: string } | null {
        let kind: ServerKind;
        try {
            kind = this.store.get().serverKind;
        } catch {
            return null;
        }
        if (kind !== "local") {
            return null;
        }
        const origin = this.managedOrigin();
        if (origin === null) {
            return null;
        }
        const loaded = loadSecrets(this.paths.secretsPath, { safeStorage: this.safeStorage });
        if (!loaded.ok) {
            return null;
        }
        const token = loaded.record.adminToken;
        if (token === null || token.trim() === "") {
            return null;
        }
        return { origin, token };
    }

    revealToken(): LocalTokenResult {
        const loaded = loadSecrets(this.paths.secretsPath, { safeStorage: this.safeStorage });
        if (!loaded.ok) {
            return { ok: false, code: "secrets_unavailable" };
        }
        const token = loaded.record.adminToken;
        if (token === null || token.trim() === "") {
            return { ok: false, code: "token_unavailable" };
        }
        return { ok: true, token };
    }

    async openFolder(kind: LocalFolderKind): Promise<LocalOpenFolderResult> {
        const directory = kind === "data" ? this.paths.dataDir : this.paths.logsDir;
        try {
            mkdirSync(directory, { recursive: true, mode: 0o700 });
        } catch {
            return { ok: false, code: "open_failed" };
        }
        try {
            const result = this.options.openPath === undefined ? "" : await this.options.openPath(directory);
            if (typeof result === "string" && result !== "") {
                return { ok: false, code: "open_failed" };
            }
            return { ok: true };
        } catch {
            return { ok: false, code: "open_failed" };
        }
    }
}

export function emptyControllerState(): LocalServerState {
    return emptyLocalServerState();
}
