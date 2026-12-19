import { describe, expect, it } from "vitest";
import { buildPopupWindowOptions, buildWebPreferences, type HardenedWebPreferences } from "./prefs.js";

const desktopPreload = "/app/out/preload/connect.js";
const consoleHostPreload = "/app/out/preload/console-host.js";

function expectHardened(preferences: HardenedWebPreferences): void {
    expect(preferences.contextIsolation).toBe(true);
    expect(preferences.nodeIntegration).toBe(false);
    expect(preferences.sandbox).toBe(true);
    expect(preferences.webviewTag).toBe(false);
    expect(preferences.navigateOnDragDrop).toBe(false);
    expect(preferences.allowRunningInsecureContent).toBe(false);
    expect(preferences.webSecurity).toBe(true);
}

describe("buildWebPreferences", () => {
    it("attaches the desktop preload only to local content", () => {
        const local = buildWebPreferences("local", {
            desktop: desktopPreload,
            consoleHost: consoleHostPreload,
        });
        expectHardened(local);
        expect(local.preload).toBe(desktopPreload);
    });

    it("attaches the console-host preload only to remote content", () => {
        const remote = buildWebPreferences("remote", {
            desktop: desktopPreload,
            consoleHost: consoleHostPreload,
        });
        expectHardened(remote);
        expect(remote.preload).toBe(consoleHostPreload);
    });

    it("never attaches a preload to popup content", () => {
        const popup = buildWebPreferences("popup", {
            desktop: desktopPreload,
            consoleHost: consoleHostPreload,
        });
        expectHardened(popup);
        expect("preload" in popup).toBe(false);
        expect(popup.preload).toBeUndefined();
    });

    it("requires the desktop preload path for local content", () => {
        expect(() => buildWebPreferences("local", { desktop: null, consoleHost: consoleHostPreload })).toThrow();
        expect(() => buildWebPreferences("local", { desktop: "", consoleHost: consoleHostPreload })).toThrow();
    });

    it("requires the console-host preload path for remote content", () => {
        expect(() => buildWebPreferences("remote", { desktop: desktopPreload, consoleHost: null })).toThrow();
        expect(() => buildWebPreferences("remote", { desktop: desktopPreload, consoleHost: "  " })).toThrow();
    });
});

describe("buildPopupWindowOptions", () => {
    it("hardens popup windows without a preload", () => {
        const options = buildPopupWindowOptions("#151719");
        expect(options.show).toBe(true);
        expect(options.backgroundColor).toBe("#151719");
        expect(options.autoHideMenuBar).toBe(true);
        expectHardened(options.webPreferences);
        expect("preload" in options.webPreferences).toBe(false);
    });
});
