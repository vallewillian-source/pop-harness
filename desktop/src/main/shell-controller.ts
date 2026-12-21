import type {
    CancelAction,
    LocalServerKind,
    LocalServerState,
    Locale,
    ProbeErrorCode,
    ProbeResult,
    RetryResult,
    SaveServerResult,
    ServerChoice,
    ServerState,
} from "../shared/bridge.js";
import type { ProductProfile } from "../shared/product.js";
import { normalizeServerInput } from "../shared/url.js";
import { APP_ORIGIN, OFFLINE_RETRY_INTERVAL_MS, type AppPage } from "./constants.js";
import { isOfflineFailureTrigger, type GuardContext } from "./guards.js";
import { loginUrlOrigin } from "./probe.js";
import { emptySettings, type ServerKind, type Settings, type WindowState } from "./settings-store.js";

export interface SettingsPort {
    load(): Settings;
    get(): Settings;
    setServer(server: string | null): Settings;
    setServerKind(serverKind: ServerKind): Settings;
    setWindowState(windowState: WindowState): Settings;
}

export interface LocalServerPort {
    configured(): boolean;
    isActive(): boolean;
    localOrigin(): string | null;
    start(): Promise<LocalServerState>;
    stop(): Promise<LocalServerState>;
}

export interface ShellSurface {
    loadLocal(page: AppPage): void;
    loadRemote(url: string): void;
    isVisible(): boolean;
    isMinimized(): boolean;
    isDestroyed(): boolean;
}

export interface TimerApi {
    setInterval(callback: () => void, ms: number): unknown;
    clearInterval(handle: unknown): void;
}

export type ShellMode = "starting" | "setup" | "connect" | "local" | "remote" | "offline";

export type ReturnTarget = "remote" | "offline";

export type ShellControllerDeps = {
    profile: ProductProfile;
    logoDataUrl: string | null;
    locale: Locale;
    store: SettingsPort;
    surface: ShellSurface;
    probe: (origin: string) => Promise<ProbeResult>;
    local?: LocalServerPort;
    timer?: TimerApi;
    appOrigin?: string;
};

type ProbeCandidate = {
    origin: string;
    token: number;
};

type SetupReturn = {
    mode: "remote" | "offline" | "connect";
    origin: string | null;
};

type LocalPageReturn = {
    mode: "remote" | "offline" | "connect" | "setup";
    origin: string | null;
};

const defaultTimer: TimerApi = {
    setInterval: (callback, ms) => globalThis.setInterval(callback, ms),
    clearInterval: (handle) => {
        globalThis.clearInterval(handle as ReturnType<typeof setInterval>);
    },
};

export class ShellController {
    private mode: ShellMode = "starting";
    private settings: Settings = emptySettings();
    private serverKind: LocalServerKind = null;
    private savedServer: string | null = null;
    private effectiveOrigin: string | null = null;
    private setupReturn: SetupReturn | null = null;
    private localPageReturn: LocalPageReturn | null = null;
    private readonly loginOrigins = new Map<string, string | null>();
    private canCancel = false;
    private returnTarget: ReturnTarget | null = null;
    private lastOfflineCode: ProbeErrorCode = "unreachable";
    private offlineTimer: unknown = null;
    private probeToken = 0;
    private testToken = 0;
    private candidate: ProbeCandidate | null = null;
    private readonly timer: TimerApi;

    constructor(private readonly deps: ShellControllerDeps) {
        this.timer = deps.timer ?? defaultTimer;
    }

    private get isFixed(): boolean {
        return this.deps.profile.server.mode === "fixed";
    }

    private get localEnabled(): boolean {
        const server = this.deps.profile.server;
        return server.mode === "prompt" && server.local === true;
    }

    private fixedOrigin(): string | null {
        const server = this.deps.profile.server;
        return server.mode === "fixed" ? server.url : null;
    }

    private loadSettings(): Settings {
        try {
            this.settings = this.deps.store.load();
        } catch {
            this.settings = emptySettings();
        }
        return this.settings;
    }

    async start(): Promise<void> {
        this.loadSettings();
        this.savedServer = this.isFixed ? null : this.settings.server;
        this.serverKind = this.isFixed ? null : this.settings.serverKind;
        if (this.isFixed) {
            const fixed = this.fixedOrigin();
            if (fixed === null) {
                this.enterConnect(false, null);
                return;
            }
            this.effectiveOrigin = fixed;
            await this.attemptProbe(fixed, true);
            return;
        }
        if (this.serverKind === "local") {
            if (!this.localEnabled || this.deps.local === undefined) {
                this.effectiveOrigin = null;
                this.enterConnect(false, null);
                return;
            }
            if (!this.deps.local.configured()) {
                this.enterSetup();
                return;
            }
            await this.startLocalAndConnect();
            return;
        }
        if (this.savedServer === null) {
            this.effectiveOrigin = null;
            if (this.localEnabled) {
                this.enterSetup();
                return;
            }
            this.enterConnect(false, null);
            return;
        }
        this.effectiveOrigin = this.savedServer;
        await this.attemptProbe(this.savedServer, true);
    }

    resume(): void {
        if (this.mode === "starting") {
            void this.start();
            return;
        }
        if (this.mode === "setup") {
            this.deps.surface.loadLocal("setup");
            return;
        }
        if (this.mode === "local") {
            this.deps.surface.loadLocal("localServer");
            return;
        }
        if (this.mode === "connect") {
            this.deps.surface.loadLocal("connect");
            return;
        }
        if (this.mode === "offline") {
            this.deps.surface.loadLocal("offline");
            this.startOfflineTimer();
            return;
        }
        if (this.mode === "remote" && this.effectiveOrigin !== null) {
            this.deps.surface.loadRemote(this.effectiveOrigin);
        }
    }

    getMode(): ShellMode {
        return this.mode;
    }

    guardContext(): GuardContext {
        const serverOrigin = this.effectiveOrigin ?? (this.isFixed ? this.fixedOrigin() : this.savedServer);
        const loginOrigin = serverOrigin !== null ? this.loginOrigins.get(serverOrigin) ?? null : null;
        return {
            serverOrigin,
            loginOrigin,
            appOrigin: this.deps.appOrigin ?? APP_ORIGIN,
        };
    }

    getServerState(): ServerState {
        return {
            profile: this.deps.profile,
            server: this.isFixed ? this.fixedOrigin() : this.savedServer,
            canCancel: (this.mode === "connect" || this.mode === "setup" || this.mode === "local") && this.canCancel,
            locale: this.deps.locale,
            logoDataUrl: this.deps.logoDataUrl,
            local: {
                enabled: this.localEnabled,
                serverKind: this.isFixed ? null : this.serverKind,
                origin: this.isFixed ? null : this.deps.local?.localOrigin() ?? null,
            },
        };
    }

    localeValue(): Locale {
        return this.deps.locale;
    }

    async testServer(input: string): Promise<ProbeResult> {
        const normalized = normalizeServerInput(input);
        if (!normalized.ok) {
            return { ok: false, code: "invalid_address" };
        }
        const token = ++this.testToken;
        this.candidate = null;
        const result = await this.deps.probe(normalized.origin);
        if (token !== this.testToken) {
            return result;
        }
        if (result.ok) {
            this.loginOrigins.set(normalized.origin, loginUrlOrigin(result.loginUrl));
            this.candidate = { origin: normalized.origin, token };
        } else {
            this.candidate = null;
        }
        return result;
    }

    saveServer(origin: string): SaveServerResult {
        const normalized = normalizeServerInput(origin);
        if (!normalized.ok || normalized.origin !== origin) {
            return { ok: false, code: "invalid_address" };
        }
        if (this.isFixed) {
            return { ok: false, code: "not_prompt_mode" };
        }
        if (this.mode !== "connect") {
            return { ok: false, code: "invalid_address" };
        }
        const candidate = this.candidate;
        if (candidate === null || candidate.origin !== origin || candidate.token !== this.testToken) {
            return { ok: false, code: "invalid_address" };
        }
        try {
            this.deps.store.setServer(origin);
        } catch {
            return { ok: false, code: "write_failed" };
        }
        this.savedServer = origin;
        this.serverKind = "remote";
        this.enterRemote(origin);
        return { ok: true, origin };
    }

    cancel(action?: CancelAction): void {
        const resolved = action ?? "back";
        if (resolved === "back") {
            if (this.mode === "setup" && this.setupReturn !== null) {
                const target = this.setupReturn;
                this.setupReturn = null;
                this.restoreReturn(target.mode, target.origin);
                return;
            }
            if (this.mode === "local" && this.localPageReturn !== null) {
                const target = this.localPageReturn;
                this.localPageReturn = null;
                this.restoreReturn(target.mode, target.origin);
                return;
            }
        }
        if (resolved === "change_server") {
            if (this.isFixed) {
                return;
            }
            if (this.savedServer === null) {
                return;
            }
            if (this.mode === "connect") {
                return;
            }
            const target: ReturnTarget = this.mode === "offline" ? "offline" : "remote";
            this.enterConnect(true, target);
            return;
        }
        if (this.mode !== "connect" || !this.canCancel || this.returnTarget === null) {
            return;
        }
        const target = this.returnTarget;
        this.canCancel = false;
        this.returnTarget = null;
        if (target === "remote") {
            const origin = this.isFixed ? this.fixedOrigin() : this.savedServer ?? this.effectiveOrigin;
            if (origin === null) {
                return;
            }
            this.enterRemote(origin);
            return;
        }
        const origin = this.effectiveOrigin ?? (this.isFixed ? this.fixedOrigin() : this.savedServer);
        if (origin === null) {
            return;
        }
        this.enterOffline(origin, this.lastOfflineCode);
    }

    openConnectFromMenu(): void {
        if (this.isFixed) {
            return;
        }
        if (this.mode === "connect") {
            return;
        }
        if (this.mode === "starting") {
            return;
        }
        const origin = this.savedServer ?? this.effectiveOrigin;
        if (origin === null) {
            return;
        }
        const target: ReturnTarget = this.mode === "offline" ? "offline" : "remote";
        this.enterConnect(true, target);
    }

    openChangeServerFromMenu(): void {
        if (this.isFixed) {
            return;
        }
        if (this.localEnabled) {
            this.openChoiceFromMenu();
            return;
        }
        this.openConnectFromMenu();
    }

    openChoiceFromMenu(): void {
        if (this.isFixed || !this.localEnabled) {
            return;
        }
        if (this.mode === "starting" || this.mode === "setup") {
            return;
        }
        const origin = this.effectiveOrigin ?? this.savedServer ?? this.deps.local?.localOrigin() ?? null;
        if (this.mode === "remote" || this.mode === "offline" || this.mode === "connect") {
            this.setupReturn = { mode: this.mode, origin };
        } else {
            this.setupReturn = null;
        }
        this.showSetupPage();
    }

    backToChoice(): void {
        if (this.isFixed || !this.localEnabled) {
            return;
        }
        if (this.mode !== "connect") {
            return;
        }
        this.enterSetup();
    }

    openLocalFromMenu(): void {
        if (this.isFixed || !this.localEnabled) {
            return;
        }
        if (this.mode === "starting" || this.mode === "local") {
            return;
        }
        const origin = this.effectiveOrigin ?? this.savedServer ?? this.deps.local?.localOrigin() ?? null;
        this.localPageReturn = {
            mode: this.mode === "remote" || this.mode === "offline" || this.mode === "connect" || this.mode === "setup"
                ? this.mode
                : "connect",
            origin,
        };
        this.showLocalPage();
    }

    async choose(choice: ServerChoice): Promise<void> {
        if (this.isFixed) {
            return;
        }
        if (choice === "local") {
            if (!this.localEnabled || this.deps.local === undefined) {
                return;
            }
            if (this.mode === "offline" && this.serverKind === "local") {
                this.openLocalFromOffline();
                return;
            }
            try {
                this.deps.store.setServerKind("local");
            } catch {
                return;
            }
            this.serverKind = "local";
            this.savedServer = null;
            this.effectiveOrigin = null;
            this.setupReturn = null;
            if (this.deps.local.configured()) {
                await this.startLocalAndConnect();
                return;
            }
            this.enterSetup();
            return;
        }
        const wasLocal = this.serverKind === "local";
        if (this.deps.local !== undefined && (wasLocal || this.deps.local.isActive())) {
            try {
                await this.deps.local.stop();
            } catch {
                void 0;
            }
        }
        if (wasLocal) {
            try {
                this.deps.store.setServerKind(null);
            } catch {
                return;
            }
            this.serverKind = null;
            this.savedServer = null;
            this.effectiveOrigin = null;
            this.setupReturn = null;
            this.enterConnect(false, null);
            return;
        }
        this.setupReturn = null;
        if (this.savedServer !== null) {
            this.enterConnect(true, "remote");
            return;
        }
        this.effectiveOrigin = null;
        this.enterConnect(false, null);
    }

    private openLocalFromOffline(): void {
        this.localPageReturn = { mode: "offline", origin: this.effectiveOrigin };
        this.showLocalPage();
    }

    private async startLocalAndConnect(): Promise<void> {
        const local = this.deps.local;
        if (local === undefined) {
            this.effectiveOrigin = null;
            this.enterSetup();
            return;
        }
        let state: LocalServerState;
        try {
            state = await local.start();
        } catch {
            const fallback = local.localOrigin();
            this.effectiveOrigin = fallback;
            if (fallback !== null) {
                this.enterOffline(fallback, "unreachable");
            } else {
                this.enterSetup();
            }
            return;
        }
        const origin =
            state.status === "running" && state.port !== null ? `http://127.0.0.1:${state.port}` : null;
        if (origin === null) {
            const fallback = local.localOrigin();
            this.effectiveOrigin = fallback;
            if (fallback !== null) {
                this.enterOffline(fallback, "unreachable");
            } else {
                this.enterSetup();
            }
            return;
        }
        this.effectiveOrigin = origin;
        await this.attemptProbe(origin, true);
    }

    async retry(): Promise<RetryResult> {
        if (this.mode !== "offline") {
            return { ok: false, code: "invalid_address" };
        }
        const origin = this.effectiveOrigin;
        if (origin === null) {
            return { ok: false, code: "invalid_address" };
        }
        const result = await this.attemptProbe(origin, false);
        if (result.ok) {
            return { ok: true };
        }
        return { ok: false, code: result.code };
    }

    handleRemoteFailLoad(errorCode: number, isMainFrame: boolean): void {
        if (!isOfflineFailureTrigger(errorCode, isMainFrame)) {
            return;
        }
        if (this.deps.surface.isDestroyed()) {
            return;
        }
        if (this.mode !== "remote") {
            return;
        }
        const origin = this.effectiveOrigin;
        if (origin === null) {
            return;
        }
        this.enterOffline(origin, "unreachable");
    }

    handleWindowClosed(): void {
        this.stopOfflineTimer();
        this.invalidateProbes();
    }

    dispose(): void {
        this.stopOfflineTimer();
        this.invalidateProbes();
    }

    private invalidateCandidate(): void {
        this.testToken += 1;
        this.candidate = null;
    }

    private invalidateProbes(): void {
        this.probeToken += 1;
        this.invalidateCandidate();
    }

    private async attemptProbe(origin: string, reloadOfflineOnFailure: boolean): Promise<ProbeResult> {
        const token = ++this.probeToken;
        this.invalidateCandidate();
        const result = await this.deps.probe(origin);
        if (token !== this.probeToken) {
            return result;
        }
        if (result.ok) {
            this.loginOrigins.set(origin, loginUrlOrigin(result.loginUrl));
            this.enterRemote(origin);
            return result;
        }
        this.effectiveOrigin = origin;
        if (this.mode === "offline" && !reloadOfflineOnFailure) {
            this.lastOfflineCode = result.code;
            return result;
        }
        this.enterOffline(origin, result.code);
        return result;
    }

    private enterRemote(origin: string): void {
        this.effectiveOrigin = origin;
        this.mode = "remote";
        this.invalidateProbes();
        this.stopOfflineTimer();
        this.canCancel = false;
        this.returnTarget = null;
        this.setupReturn = null;
        this.localPageReturn = null;
        this.lastOfflineCode = "unreachable";
        this.deps.surface.loadRemote(origin);
    }

    private enterConnect(canCancel: boolean, returnTarget: ReturnTarget | null): void {
        this.mode = "connect";
        this.canCancel = canCancel;
        this.returnTarget = returnTarget;
        this.setupReturn = null;
        this.localPageReturn = null;
        this.invalidateProbes();
        this.stopOfflineTimer();
        this.deps.surface.loadLocal("connect");
    }

    private enterOffline(origin: string, code: ProbeErrorCode): void {
        this.effectiveOrigin = origin;
        this.mode = "offline";
        this.lastOfflineCode = code;
        this.canCancel = false;
        this.returnTarget = null;
        this.setupReturn = null;
        this.localPageReturn = null;
        this.invalidateProbes();
        this.deps.surface.loadLocal("offline");
        this.startOfflineTimer();
    }

    private enterSetup(): void {
        this.setupReturn = null;
        this.showSetupPage();
    }

    private showSetupPage(): void {
        this.mode = "setup";
        this.canCancel = this.setupReturn !== null;
        this.returnTarget = null;
        this.localPageReturn = null;
        this.invalidateProbes();
        this.stopOfflineTimer();
        this.deps.surface.loadLocal("setup");
    }

    private showLocalPage(): void {
        this.mode = "local";
        this.canCancel = this.localPageReturn !== null;
        this.returnTarget = null;
        this.invalidateProbes();
        this.stopOfflineTimer();
        this.deps.surface.loadLocal("localServer");
    }

    private restoreReturn(
        mode: "remote" | "offline" | "connect" | "setup",
        origin: string | null,
    ): void {
        if (mode === "remote") {
            if (origin !== null) {
                this.enterRemote(origin);
            } else {
                this.enterConnect(false, null);
            }
            return;
        }
        if (mode === "offline") {
            if (origin !== null) {
                this.enterOffline(origin, this.lastOfflineCode);
            } else {
                this.enterConnect(false, null);
            }
            return;
        }
        if (mode === "setup") {
            this.mode = "setup";
            this.canCancel = this.setupReturn !== null;
            this.returnTarget = null;
            this.localPageReturn = null;
            this.invalidateProbes();
            this.stopOfflineTimer();
            this.deps.surface.loadLocal("setup");
            return;
        }
        this.enterConnect(false, null);
    }

    private startOfflineTimer(): void {
        this.stopOfflineTimer();
        this.offlineTimer = this.timer.setInterval(() => {
            this.autoRetry();
        }, OFFLINE_RETRY_INTERVAL_MS);
    }

    private stopOfflineTimer(): void {
        if (this.offlineTimer !== null) {
            this.timer.clearInterval(this.offlineTimer);
            this.offlineTimer = null;
        }
    }

    private autoRetry(): void {
        if (this.mode !== "offline") {
            this.stopOfflineTimer();
            return;
        }
        if (this.deps.surface.isDestroyed() || !this.deps.surface.isVisible() || this.deps.surface.isMinimized()) {
            return;
        }
        void this.retry();
    }
}
