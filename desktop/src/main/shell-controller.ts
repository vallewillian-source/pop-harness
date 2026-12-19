import type {
    CancelAction,
    Locale,
    ProbeErrorCode,
    ProbeResult,
    RetryResult,
    SaveServerResult,
    ServerState,
} from "../shared/bridge.js";
import type { ProductProfile } from "../shared/product.js";
import { isHttpOrigin } from "../shared/product.js";
import { normalizeServerInput } from "../shared/url.js";
import { APP_ORIGIN, OFFLINE_RETRY_INTERVAL_MS, type AppPage } from "./constants.js";
import { isOfflineFailureTrigger, type GuardContext } from "./guards.js";
import { loginUrlOrigin } from "./probe.js";
import { emptySettings, type Settings, type WindowState } from "./settings-store.js";

export interface SettingsPort {
    load(): Settings;
    get(): Settings;
    setServer(server: string | null): Settings;
    setWindowState(windowState: WindowState): Settings;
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

export type ShellMode = "starting" | "connect" | "remote" | "offline";

export type ReturnTarget = "remote" | "offline";

export type ShellControllerDeps = {
    profile: ProductProfile;
    logoDataUrl: string | null;
    locale: Locale;
    store: SettingsPort;
    surface: ShellSurface;
    probe: (origin: string) => Promise<ProbeResult>;
    timer?: TimerApi;
    appOrigin?: string;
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
    private savedServer: string | null = null;
    private effectiveOrigin: string | null = null;
    private readonly loginOrigins = new Map<string, string | null>();
    private canCancel = false;
    private returnTarget: ReturnTarget | null = null;
    private lastOfflineCode: ProbeErrorCode = "unreachable";
    private offlineTimer: unknown = null;
    private probeToken = 0;
    private readonly timer: TimerApi;

    constructor(private readonly deps: ShellControllerDeps) {
        this.timer = deps.timer ?? defaultTimer;
    }

    private get isFixed(): boolean {
        return this.deps.profile.server.mode === "fixed";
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
        if (this.savedServer === null) {
            this.effectiveOrigin = null;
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
            canCancel: this.mode === "connect" && this.canCancel,
            locale: this.deps.locale,
            logoDataUrl: this.deps.logoDataUrl,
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
        const result = await this.deps.probe(normalized.origin);
        if (result.ok) {
            this.loginOrigins.set(normalized.origin, loginUrlOrigin(result.loginUrl));
        }
        return result;
    }

    saveServer(origin: string): SaveServerResult {
        if (!isHttpOrigin(origin)) {
            return { ok: false, code: "invalid_address" };
        }
        if (this.isFixed) {
            return { ok: false, code: "not_prompt_mode" };
        }
        try {
            this.deps.store.setServer(origin);
        } catch {
            return { ok: false, code: "write_failed" };
        }
        this.savedServer = origin;
        this.effectiveOrigin = origin;
        this.mode = "remote";
        this.probeToken += 1;
        this.stopOfflineTimer();
        this.canCancel = false;
        this.returnTarget = null;
        this.lastOfflineCode = "unreachable";
        this.deps.surface.loadRemote(origin);
        return { ok: true, origin };
    }

    cancel(action?: CancelAction): void {
        const resolved = action ?? "back";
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
            this.effectiveOrigin = origin;
            this.mode = "remote";
            this.stopOfflineTimer();
            this.deps.surface.loadRemote(origin);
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
        if (this.mode !== "remote") {
            return;
        }
        const origin = this.effectiveOrigin;
        if (origin === null) {
            return;
        }
        this.enterOffline(origin, "unreachable");
    }

    dispose(): void {
        this.stopOfflineTimer();
        this.probeToken += 1;
    }

    private async attemptProbe(origin: string, reloadOfflineOnFailure: boolean): Promise<ProbeResult> {
        const token = ++this.probeToken;
        const result = await this.deps.probe(origin);
        if (token !== this.probeToken) {
            return result;
        }
        if (result.ok) {
            this.loginOrigins.set(origin, loginUrlOrigin(result.loginUrl));
            this.effectiveOrigin = origin;
            this.mode = "remote";
            this.stopOfflineTimer();
            this.canCancel = false;
            this.returnTarget = null;
            this.lastOfflineCode = "unreachable";
            this.deps.surface.loadRemote(origin);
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

    private enterConnect(canCancel: boolean, returnTarget: ReturnTarget | null): void {
        this.mode = "connect";
        this.canCancel = canCancel;
        this.returnTarget = returnTarget;
        this.stopOfflineTimer();
        this.deps.surface.loadLocal("connect");
    }

    private enterOffline(origin: string, code: ProbeErrorCode): void {
        this.effectiveOrigin = origin;
        this.mode = "offline";
        this.lastOfflineCode = code;
        this.canCancel = false;
        this.returnTarget = null;
        this.deps.surface.loadLocal("offline");
        this.startOfflineTimer();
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
