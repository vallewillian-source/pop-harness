import { describe, expect, it } from "vitest";
import type { MenuItemSpec } from "./menu.js";
import {
    buildTrayMenuTemplate,
    resolveTrayIconPath,
    TrayManager,
    type TrayFactoryLike,
    type TrayLike,
} from "./tray.js";

class FakeTray implements TrayLike {
    menu: unknown = null;
    tooltip: string | null = null;
    destroyed = false;
    private clickListener: (() => void) | null = null;

    setContextMenu(menu: unknown): void {
        this.menu = menu;
    }

    setToolTip(tooltip: string): void {
        this.tooltip = tooltip;
    }

    onClick(listener: () => void): void {
        this.clickListener = listener;
    }

    emitClick(): void {
        this.clickListener?.();
    }

    destroy(): void {
        this.destroyed = true;
    }
}

function setup(icon: unknown = { kind: "native-image" }) {
    const created: FakeTray[] = [];
    const createdIcons: unknown[] = [];
    const factory: TrayFactoryLike = {
        create: (candidate) => {
            createdIcons.push(candidate);
            const tray = new FakeTray();
            created.push(tray);
            return tray;
        },
    };
    const actions = { open: 0, local: 0, quit: 0 };
    const templates: MenuItemSpec[][] = [];
    const manager = new TrayManager({
        factory,
        menuTarget: {
            buildFromTemplate: (template) => {
                templates.push(template);
                return { template };
            },
            setApplicationMenu: () => undefined,
        },
        icon,
        tooltip: "POP Harness",
        actions: {
            onOpen: () => {
                actions.open += 1;
            },
            onOpenLocalServer: () => {
                actions.local += 1;
            },
            onQuit: () => {
                actions.quit += 1;
            },
        },
    });
    return { actions, created, createdIcons, manager, templates };
}

describe("buildTrayMenuTemplate", () => {
    it("contains Open, Local server and Quit in order with actions wired", () => {
        const calls: string[] = [];
        const template = buildTrayMenuTemplate({
            onOpen: () => calls.push("open"),
            onOpenLocalServer: () => calls.push("local"),
            onQuit: () => calls.push("quit"),
        });
        expect(template.map((item) => item.label)).toEqual(["Open", "Local server…", "Quit"]);
        expect(template.map((item) => item.id)).toEqual(["tray-open", "tray-local-server", "tray-quit"]);
        template[0]!.click?.();
        template[1]!.click?.();
        template[2]!.click?.();
        expect(calls).toEqual(["open", "local", "quit"]);
    });
});

describe("resolveTrayIconPath", () => {
    it("prefers tray.png and falls back to icon.png", () => {
        const both = (path: string) => path.endsWith("tray.png") || path.endsWith("icon.png");
        expect(resolveTrayIconPath("/profile", both)).toBe("/profile/icons/tray.png");
        const fallback = (path: string) => path.endsWith("icon.png");
        expect(resolveTrayIconPath("/profile", fallback)).toBe("/profile/icons/icon.png");
        expect(resolveTrayIconPath("/profile", () => false)).toBeNull();
    });
});

describe("TrayManager", () => {
    it("creates the tray once with tooltip and menu when shown", () => {
        const { actions, created, createdIcons, manager, templates } = setup();
        expect(manager.isActive()).toBe(false);
        manager.sync(true);
        manager.sync(true);
        expect(manager.isActive()).toBe(true);
        expect(created).toHaveLength(1);
        expect(createdIcons).toEqual([{ kind: "native-image" }]);
        expect(created[0]!.tooltip).toBe("POP Harness");
        expect(templates).toHaveLength(1);
        expect(templates[0]!.map((item) => item.label)).toEqual(["Open", "Local server…", "Quit"]);
        created[0]!.emitClick();
        expect(actions.open).toBe(1);
    });

    it("wires the menu actions to open, local server and quit", () => {
        const { actions, manager, templates } = setup();
        manager.sync(true);
        const template = templates[0]!;
        template[0]!.click?.();
        template[1]!.click?.();
        template[2]!.click?.();
        expect(actions).toEqual({ open: 1, local: 1, quit: 1 });
    });

    it("destroys the tray when hidden and recreates it when shown again", () => {
        const { created, manager } = setup();
        manager.sync(true);
        manager.sync(false);
        expect(created[0]!.destroyed).toBe(true);
        expect(manager.isActive()).toBe(false);
        manager.sync(false);
        expect(created).toHaveLength(1);
        manager.sync(true);
        expect(created).toHaveLength(2);
        expect(manager.isActive()).toBe(true);
        manager.destroy();
        expect(created[1]!.destroyed).toBe(true);
        expect(manager.isActive()).toBe(false);
    });

    it("never creates a tray without an icon", () => {
        const { created, manager } = setup(null);
        manager.sync(true);
        expect(created).toHaveLength(0);
        expect(manager.isActive()).toBe(false);
        manager.sync(false);
        expect(manager.isActive()).toBe(false);
    });
});
