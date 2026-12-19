import { describe, expect, it } from "vitest";
import { buildPopupWindowOptions, buildWebPreferences, type HardenedWebPreferences } from "./prefs.js";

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
    it("attaches the preload only to local content", () => {
        const local = buildWebPreferences("local", "/app/out/preload/connect.js");
        expectHardened(local);
        expect(local.preload).toBe("/app/out/preload/connect.js");
    });

    it("never attaches a preload to remote content", () => {
        const remote = buildWebPreferences("remote", "/app/out/preload/connect.js");
        expectHardened(remote);
        expect("preload" in remote).toBe(false);
        expect(remote.preload).toBeUndefined();
    });

    it("never attaches a preload to popup content", () => {
        const popup = buildWebPreferences("popup", "/app/out/preload/connect.js");
        expectHardened(popup);
        expect("preload" in popup).toBe(false);
    });

    it("requires a preload path for local content", () => {
        expect(() => buildWebPreferences("local", null)).toThrow();
        expect(() => buildWebPreferences("local", "")).toThrow();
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
