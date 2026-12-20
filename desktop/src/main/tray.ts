import { existsSync } from "node:fs";
import { join } from "node:path";
import type { MenuItemSpec, MenuTarget } from "./menu.js";

export const TRAY_ICON_FILENAME = "tray.png";
export const TRAY_FALLBACK_ICON_FILENAME = "icon.png";

export type TrayMenuActions = {
    onOpen: () => void;
    onOpenLocalServer: () => void;
    onQuit: () => void;
};

export type TrayMenuLabels = {
    open: string;
    localServer: string;
    quit: string;
};

export const DEFAULT_TRAY_LABELS: TrayMenuLabels = {
    open: "Open",
    localServer: "Local server…",
    quit: "Quit",
};

export interface TrayLike {
    setContextMenu(menu: unknown): void;
    setToolTip(tooltip: string): void;
    onClick?(listener: () => void): void;
    destroy(): void;
}

export interface TrayFactoryLike {
    create(icon: unknown): TrayLike;
}

export type TrayManagerDeps = {
    factory: TrayFactoryLike;
    menuTarget: MenuTarget;
    icon: unknown | null;
    tooltip: string;
    actions: TrayMenuActions;
    labels?: TrayMenuLabels;
};

export function buildTrayMenuTemplate(actions: TrayMenuActions, labels: TrayMenuLabels = DEFAULT_TRAY_LABELS): MenuItemSpec[] {
    return [
        { id: "tray-open", label: labels.open, click: actions.onOpen },
        { id: "tray-local-server", label: labels.localServer, click: actions.onOpenLocalServer },
        { id: "tray-quit", label: labels.quit, click: actions.onQuit },
    ];
}

export function resolveTrayIconPath(
    profileDir: string,
    exists: (path: string) => boolean = existsSync,
): string | null {
    const trayPath = join(profileDir, "icons", TRAY_ICON_FILENAME);
    if (exists(trayPath)) {
        return trayPath;
    }
    const fallbackPath = join(profileDir, "icons", TRAY_FALLBACK_ICON_FILENAME);
    if (exists(fallbackPath)) {
        return fallbackPath;
    }
    return null;
}

export class TrayManager {
    private tray: TrayLike | null = null;

    constructor(private readonly deps: TrayManagerDeps) {}

    isActive(): boolean {
        return this.tray !== null;
    }

    sync(visible: boolean): void {
        if (!visible) {
            this.destroy();
            return;
        }
        if (this.tray !== null || this.deps.icon === null) {
            return;
        }
        const tray = this.deps.factory.create(this.deps.icon);
        this.tray = tray;
        tray.setToolTip(this.deps.tooltip);
        const template = buildTrayMenuTemplate(this.deps.actions, this.deps.labels);
        tray.setContextMenu(this.deps.menuTarget.buildFromTemplate(template));
        tray.onClick?.(() => this.deps.actions.onOpen());
    }

    destroy(): void {
        const tray = this.tray;
        if (tray === null) {
            return;
        }
        this.tray = null;
        tray.destroy();
    }
}
