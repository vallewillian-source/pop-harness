import { mkdirSync, unlinkSync, writeFileSync } from "node:fs";
import { posix, win32 } from "node:path";
import type { ServerKind } from "../settings-store.js";

export const BACKGROUND_ARG = "--background";

export type LoginItemSettings = {
    openAtLogin: boolean;
    args: string[];
};

export type LoginItemResult =
    | { ok: true; platform: NodeJS.Platform; autostartPath: string | null }
    | { ok: false; code: "unsupported_platform" | "exec_unavailable" | "write_failed"; message: string };

export type ApplyLoginItemDeps = {
    platform: NodeJS.Platform;
    enabled: boolean;
    setLoginItemSettings?: (settings: LoginItemSettings) => void;
    homeDir: string;
    env: Readonly<Record<string, string | undefined>>;
    executablePath: string;
    executableName: string;
    productName: string;
    writeAutostartFile?: (path: string, content: string) => void;
    removeAutostartFile?: (path: string) => void;
};

export type HideOnCloseInput = {
    serverKind: ServerKind;
    keepRunning: boolean;
    serverActive: boolean;
};

function pathApi(platform: NodeJS.Platform): typeof posix {
    return platform === "win32" ? win32 : posix;
}

function nonEmpty(value: string | undefined | null): string | null {
    if (typeof value !== "string") {
        return null;
    }
    const trimmed = value.trim();
    return trimmed === "" ? null : trimmed;
}

export function parseBackgroundArg(argv: readonly string[]): boolean {
    return argv.includes(BACKGROUND_ARG);
}

export function shouldHideOnClose(input: HideOnCloseInput): boolean {
    return input.serverKind === "local" && input.keepRunning && input.serverActive;
}

export function loginItemSettingsFor(enabled: boolean): LoginItemSettings {
    return { openAtLogin: enabled, args: [BACKGROUND_ARG] };
}

export function usesLoginItemSettings(platform: NodeJS.Platform): boolean {
    return platform === "darwin" || platform === "win32";
}

export function resolveBackgroundExecPath(input: {
    env: Readonly<Record<string, string | undefined>>;
    executablePath: string;
}): string | null {
    const appImage = nonEmpty(input.env["APPIMAGE"]);
    if (appImage !== null) {
        return appImage;
    }
    return nonEmpty(input.executablePath);
}

export function autostartFilePath(input: {
    platform: NodeJS.Platform;
    homeDir: string;
    env: Readonly<Record<string, string | undefined>>;
    executableName: string;
}): string {
    const api = pathApi(input.platform);
    const xdgConfigHome = nonEmpty(input.env["XDG_CONFIG_HOME"]);
    const configHome = xdgConfigHome ?? api.join(input.homeDir, ".config");
    return api.join(configHome, "autostart", `${input.executableName}.desktop`);
}

export function quoteDesktopExecValue(value: string): string {
    if (!/[ \t"\\$`]/.test(value)) {
        return value;
    }
    const escaped = value.replace(/["$`\\]/g, (character) => `\\${character}`);
    return `"${escaped}"`;
}

export function renderAutostartDesktopEntry(input: { productName: string; execPath: string }): string {
    const exec = `${quoteDesktopExecValue(input.execPath)} ${BACKGROUND_ARG}`;
    return [
        "[Desktop Entry]",
        "Type=Application",
        `Name=${input.productName}`,
        `Exec=${exec}`,
        "X-GNOME-Autostart-enabled=true",
        "NoDisplay=false",
        "",
    ].join("\n");
}

function defaultWriteAutostartFile(path: string, content: string): void {
    const directory = posix.dirname(path);
    mkdirSync(directory, { recursive: true, mode: 0o700 });
    writeFileSync(path, content, { encoding: "utf8", mode: 0o644 });
}

function defaultRemoveAutostartFile(path: string): void {
    try {
        unlinkSync(path);
    } catch (error) {
        if ((error as NodeJS.ErrnoException).code !== "ENOENT") {
            throw error;
        }
    }
}

export function applyLoginItem(deps: ApplyLoginItemDeps): LoginItemResult {
    if (usesLoginItemSettings(deps.platform)) {
        if (deps.setLoginItemSettings === undefined) {
            return { ok: false, code: "exec_unavailable", message: "login item settings are unavailable" };
        }
        try {
            deps.setLoginItemSettings(loginItemSettingsFor(deps.enabled));
        } catch (error) {
            const message = error instanceof Error ? error.message : "login item settings failed";
            return { ok: false, code: "write_failed", message };
        }
        return { ok: true, platform: deps.platform, autostartPath: null };
    }
    if (deps.platform !== "linux") {
        return {
            ok: false,
            code: "unsupported_platform",
            message: `start at login is not supported on ${deps.platform}`,
        };
    }
    const path = autostartFilePath({
        platform: deps.platform,
        homeDir: deps.homeDir,
        env: deps.env,
        executableName: deps.executableName,
    });
    if (!deps.enabled) {
        try {
            (deps.removeAutostartFile ?? defaultRemoveAutostartFile)(path);
        } catch (error) {
            const message = error instanceof Error ? error.message : "autostart removal failed";
            return { ok: false, code: "write_failed", message };
        }
        return { ok: true, platform: deps.platform, autostartPath: path };
    }
    const execPath = resolveBackgroundExecPath({
        env: deps.env,
        executablePath: deps.executablePath,
    });
    if (execPath === null) {
        return { ok: false, code: "exec_unavailable", message: "no executable path is available for autostart" };
    }
    const content = renderAutostartDesktopEntry({ productName: deps.productName, execPath });
    try {
        (deps.writeAutostartFile ?? defaultWriteAutostartFile)(path, content);
    } catch (error) {
        const message = error instanceof Error ? error.message : "autostart write failed";
        return { ok: false, code: "write_failed", message };
    }
    return { ok: true, platform: deps.platform, autostartPath: path };
}

export type BackgroundModeDeps = {
    getServerKind: () => ServerKind;
    isKeepRunning: () => boolean;
    isServerActive: () => boolean;
    hideWindow: () => void;
    presentWindow: () => void;
    reopenWindow: () => void;
    hasWindow: () => boolean;
    syncTray: (visible: boolean) => void;
};

export class BackgroundMode {
    private backgrounded = false;

    constructor(private readonly deps: BackgroundModeDeps) {}

    isBackgrounded(): boolean {
        return this.backgrounded;
    }

    closeInterceptor(): boolean {
        const hide = shouldHideOnClose({
            serverKind: this.deps.getServerKind(),
            keepRunning: this.deps.isKeepRunning(),
            serverActive: this.deps.isServerActive(),
        });
        if (!hide) {
            return false;
        }
        this.deps.hideWindow();
        this.backgrounded = true;
        this.deps.syncTray(true);
        return true;
    }

    presentOrReopen(): void {
        if (this.deps.hasWindow()) {
            this.deps.presentWindow();
        } else {
            this.deps.reopenWindow();
        }
        this.backgrounded = false;
        this.deps.syncTray(this.trayVisible());
    }

    handleActivate(): void {
        this.presentOrReopen();
    }

    handleSecondInstance(): void {
        this.presentOrReopen();
    }

    syncTray(): void {
        this.deps.syncTray(this.trayVisible());
    }

    private trayVisible(): boolean {
        return this.backgrounded || this.deps.isServerActive();
    }
}
