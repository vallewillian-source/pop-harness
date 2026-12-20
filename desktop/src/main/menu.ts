import type { ProductServerConfig } from "../shared/product.js";
import { MENU_LABELS } from "./constants.js";

export type MenuItemSpec = {
    label?: string;
    id?: string;
    role?: string;
    type?: "separator";
    submenu?: MenuItemSpec[];
    click?: () => void;
};

export type MenuOptions = {
    serverMode: ProductServerConfig["mode"];
    serverLocal?: boolean;
    platform: NodeJS.Platform;
    onChangeServer: () => void;
    onOpenLocalServer?: () => void;
};

export function buildMenuTemplate(options: MenuOptions): MenuItemSpec[] {
    const items: MenuItemSpec[] = [];
    if (options.platform === "darwin") {
        items.push({ role: "appMenu" });
    } else {
        items.push({
            label: "File",
            submenu: [{ role: "quit" }],
        });
    }
    items.push({
        label: "Edit",
        submenu: [
            { role: "undo" },
            { role: "redo" },
            { type: "separator" },
            { role: "cut" },
            { role: "copy" },
            { role: "paste" },
            { role: "selectAll" },
        ],
    });
    if (options.serverMode === "prompt") {
        const submenu: MenuItemSpec[] = [
            {
                id: "change-server",
                label: MENU_LABELS.changeServer,
                click: options.onChangeServer,
            },
        ];
        if (options.serverLocal === true) {
            submenu.push({
                id: "local-server",
                label: MENU_LABELS.localServer,
                click: options.onOpenLocalServer,
            });
        }
        items.push({
            label: "Server",
            submenu,
        });
    }
    items.push({
        label: "View",
        submenu: [
            { role: "reload" },
            { role: "forceReload" },
            { type: "separator" },
            { role: "resetZoom" },
            { role: "zoomIn" },
            { role: "zoomOut" },
            { type: "separator" },
            { role: "togglefullscreen" },
            { type: "separator" },
            {
                id: "toggle-developer-tools",
                role: "toggleDevTools",
                label: MENU_LABELS.toggleDeveloperTools,
            },
        ],
    });
    if (options.platform === "darwin") {
        items.push({ label: "Window", role: "windowMenu" });
    } else {
        items.push({
            label: "Window",
            submenu: [{ role: "minimize" }, { role: "close" }],
        });
    }
    return items;
}

export interface MenuTarget {
    buildFromTemplate(template: MenuItemSpec[]): unknown;
    setApplicationMenu(menu: unknown): void;
}

export function installMenu(menu: MenuTarget, options: MenuOptions): void {
    const template = buildMenuTemplate(options);
    menu.setApplicationMenu(menu.buildFromTemplate(template));
}

export function autoHideMenuBarFor(platform: NodeJS.Platform): boolean {
    return platform !== "darwin";
}

export function findMenuItem(items: MenuItemSpec[], id: string): MenuItemSpec | null {
    for (const item of items) {
        if (item.id === id) {
            return item;
        }
        if (item.submenu !== undefined) {
            const found = findMenuItem(item.submenu, id);
            if (found !== null) {
                return found;
            }
        }
    }
    return null;
}
