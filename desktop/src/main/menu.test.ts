import { describe, expect, it, vi } from "vitest";
import {
    autoHideMenuBarFor,
    buildMenuTemplate,
    findMenuItem,
    installMenu,
    type MenuItemSpec,
    type MenuTarget,
} from "./menu.js";

function collectRoles(items: MenuItemSpec[]): string[] {
    const roles: string[] = [];
    for (const item of items) {
        if (item.role !== undefined) {
            roles.push(item.role);
        }
        if (item.submenu !== undefined) {
            roles.push(...collectRoles(item.submenu));
        }
    }
    return roles;
}

function findMenu(items: MenuItemSpec[], label: string): MenuItemSpec | null {
    return items.find((item) => item.label === label) ?? null;
}

describe("buildMenuTemplate", () => {
    it("includes the standard Edit, View and Window roles on Linux", () => {
        const template = buildMenuTemplate({ serverMode: "prompt", platform: "linux", onChangeServer: () => undefined });
        const roles = collectRoles(template);
        for (const role of ["copy", "paste", "selectAll", "reload", "zoomIn", "zoomOut", "resetZoom", "togglefullscreen", "minimize", "close", "quit"]) {
            expect(roles).toContain(role);
        }
        const edit = findMenu(template, "Edit");
        expect(edit?.submenu?.some((item) => item.role === "copy")).toBe(true);
        expect(edit?.submenu?.some((item) => item.role === "paste")).toBe(true);
        expect(edit?.submenu?.some((item) => item.role === "selectAll")).toBe(true);
        const view = findMenu(template, "View");
        const devTools = view?.submenu?.find((item) => item.role === "toggleDevTools");
        expect(devTools?.label).toBe("Toggle Developer Tools");
        const windowMenu = findMenu(template, "Window");
        expect(windowMenu?.submenu?.map((item) => item.role)).toEqual(["minimize", "close"]);
    });

    it("adds the macOS app menu and windowMenu", () => {
        const template = buildMenuTemplate({ serverMode: "prompt", platform: "darwin", onChangeServer: () => undefined });
        expect(template[0]?.role).toBe("appMenu");
        const windowMenu = findMenu(template, "Window");
        expect(windowMenu?.role).toBe("windowMenu");
        expect(findMenu(template, "File")).toBeNull();
    });

    it("shows Change server only in prompt mode", () => {
        const prompt = buildMenuTemplate({ serverMode: "prompt", platform: "linux", onChangeServer: () => undefined });
        expect(findMenuItem(prompt, "change-server")).not.toBeNull();
        const fixed = buildMenuTemplate({ serverMode: "fixed", platform: "linux", onChangeServer: () => undefined });
        expect(findMenuItem(fixed, "change-server")).toBeNull();
        expect(findMenu(fixed, "Server")).toBeNull();
        const fixedMac = buildMenuTemplate({ serverMode: "fixed", platform: "darwin", onChangeServer: () => undefined });
        expect(findMenuItem(fixedMac, "change-server")).toBeNull();
    });

    it("shows Local server only for server.local prompt profiles and wires its click", () => {
        const onOpenLocalServer = vi.fn();
        const withLocal = buildMenuTemplate({
            serverMode: "prompt",
            serverLocal: true,
            platform: "linux",
            onChangeServer: () => undefined,
            onOpenLocalServer,
        });
        const localItem = findMenuItem(withLocal, "local-server");
        expect(localItem?.label).toBe("Local server…");
        localItem?.click?.();
        expect(onOpenLocalServer).toHaveBeenCalledTimes(1);
        const withoutLocal = buildMenuTemplate({
            serverMode: "prompt",
            serverLocal: false,
            platform: "linux",
            onChangeServer: () => undefined,
            onOpenLocalServer,
        });
        expect(findMenuItem(withoutLocal, "local-server")).toBeNull();
        const fixed = buildMenuTemplate({
            serverMode: "fixed",
            serverLocal: true,
            platform: "linux",
            onChangeServer: () => undefined,
            onOpenLocalServer,
        });
        expect(findMenuItem(fixed, "local-server")).toBeNull();
        expect(findMenu(fixed, "Server")).toBeNull();
    });

    it("wires the Change server click to the callback", () => {
        const onChangeServer = vi.fn();
        const template = buildMenuTemplate({ serverMode: "prompt", platform: "linux", onChangeServer });
        const item = findMenuItem(template, "change-server");
        expect(item?.label).toBe("Change server…");
        item?.click?.();
        expect(onChangeServer).toHaveBeenCalledTimes(1);
    });

    it("keeps developer tools under View", () => {
        const template = buildMenuTemplate({ serverMode: "fixed", platform: "win32", onChangeServer: () => undefined });
        const view = findMenu(template, "View");
        expect(view?.submenu?.some((item) => item.id === "toggle-developer-tools")).toBe(true);
        const edit = findMenu(template, "Edit");
        expect(edit?.submenu?.some((item) => item.id === "toggle-developer-tools")).toBe(false);
    });
});

describe("installMenu", () => {
    it("builds and sets the application menu", () => {
        const built = { menu: true };
        const buildFromTemplate = vi.fn(() => built);
        const setApplicationMenu = vi.fn();
        const menu: MenuTarget = { buildFromTemplate, setApplicationMenu };
        installMenu(menu, { serverMode: "prompt", platform: "linux", onChangeServer: () => undefined });
        expect(buildFromTemplate).toHaveBeenCalledTimes(1);
        expect(setApplicationMenu).toHaveBeenCalledWith(built);
    });
});

describe("autoHideMenuBarFor", () => {
    it("hides the menu bar except on macOS", () => {
        expect(autoHideMenuBarFor("darwin")).toBe(false);
        expect(autoHideMenuBarFor("linux")).toBe(true);
        expect(autoHideMenuBarFor("win32")).toBe(true);
    });
});
