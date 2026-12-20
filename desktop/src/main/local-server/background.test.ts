import { describe, expect, it } from "vitest";
import {
    applyLoginItem,
    autostartFilePath,
    BackgroundMode,
    loginItemSettingsFor,
    parseBackgroundArg,
    quoteDesktopExecValue,
    renderAutostartDesktopEntry,
    resolveBackgroundExecPath,
    shouldHideOnClose,
    type LoginItemSettings,
} from "./background.js";

describe("parseBackgroundArg", () => {
    it("detects the --background flag and ignores other arguments", () => {
        expect(parseBackgroundArg(["pop-harness", "--background"])).toBe(true);
        expect(parseBackgroundArg(["pop-harness", "--pop-user-data=/tmp/x"])).toBe(false);
        expect(parseBackgroundArg([])).toBe(false);
    });
});

describe("shouldHideOnClose", () => {
    it("hides only for a local kind with keepRunning on and an active server", () => {
        expect(shouldHideOnClose({ serverKind: "local", keepRunning: true, serverActive: true })).toBe(true);
        expect(shouldHideOnClose({ serverKind: "local", keepRunning: false, serverActive: true })).toBe(false);
        expect(shouldHideOnClose({ serverKind: "local", keepRunning: true, serverActive: false })).toBe(false);
        expect(shouldHideOnClose({ serverKind: "remote", keepRunning: true, serverActive: true })).toBe(false);
        expect(shouldHideOnClose({ serverKind: null, keepRunning: true, serverActive: true })).toBe(false);
    });
});

describe("applyLoginItem on macOS and Windows", () => {
    it("sets the login item with the --background arg on darwin", () => {
        const calls: LoginItemSettings[] = [];
        const result = applyLoginItem({
            platform: "darwin",
            enabled: true,
            setLoginItemSettings: (settings) => calls.push(settings),
            homeDir: "/Users/test",
            env: {},
            executablePath: "/Applications/POP Harness.app/Contents/MacOS/pop-harness",
            executableName: "pop-harness",
            productName: "POP Harness",
        });
        expect(result.ok).toBe(true);
        expect(calls).toEqual([{ openAtLogin: true, args: ["--background"] }]);
    });

    it("clears the login item on win32 when disabled", () => {
        const calls: LoginItemSettings[] = [];
        const result = applyLoginItem({
            platform: "win32",
            enabled: false,
            setLoginItemSettings: (settings) => calls.push(settings),
            homeDir: "C:\\Users\\test",
            env: {},
            executablePath: "C:\\Program Files\\POP Harness\\pop-harness.exe",
            executableName: "pop-harness",
            productName: "POP Harness",
        });
        expect(result.ok).toBe(true);
        expect(calls).toEqual([{ openAtLogin: false, args: ["--background"] }]);
    });

    it("reports write_failed when the login item setter throws", () => {
        const result = applyLoginItem({
            platform: "darwin",
            enabled: true,
            setLoginItemSettings: () => {
                throw new Error("denied");
            },
            homeDir: "/Users/test",
            env: {},
            executablePath: "/Applications/POP Harness.app/Contents/MacOS/pop-harness",
            executableName: "pop-harness",
            productName: "POP Harness",
        });
        expect(result.ok).toBe(false);
        if (!result.ok) {
            expect(result.code).toBe("write_failed");
        }
    });

    it("builds login item settings with the background arg", () => {
        expect(loginItemSettingsFor(true)).toEqual({ openAtLogin: true, args: ["--background"] });
        expect(loginItemSettingsFor(false)).toEqual({ openAtLogin: false, args: ["--background"] });
    });
});

describe("applyLoginItem on Linux", () => {
    it("writes the XDG autostart entry with the AppImage exec path", () => {
        const written: Array<{ path: string; content: string }> = [];
        const result = applyLoginItem({
            platform: "linux",
            enabled: true,
            homeDir: "/home/test",
            env: { APPIMAGE: "/home/test/Applications/pop-harness.AppImage" },
            executablePath: "/usr/bin/pop-harness",
            executableName: "pop-harness",
            productName: "POP Harness",
            writeAutostartFile: (path, content) => written.push({ path, content }),
            removeAutostartFile: () => undefined,
        });
        expect(result.ok).toBe(true);
        expect(written).toHaveLength(1);
        expect(written[0]!.path).toBe("/home/test/.config/autostart/pop-harness.desktop");
        expect(written[0]!.content).toContain("Exec=/home/test/Applications/pop-harness.AppImage --background");
        expect(written[0]!.content).toContain("[Desktop Entry]");
        expect(written[0]!.content).toContain("Name=POP Harness");
    });

    it("falls back to the executable path and honors XDG_CONFIG_HOME", () => {
        const written: Array<{ path: string; content: string }> = [];
        const result = applyLoginItem({
            platform: "linux",
            enabled: true,
            homeDir: "/home/test",
            env: { XDG_CONFIG_HOME: "/home/test/xdg-config" },
            executablePath: "/opt/pop-harness/pop-harness",
            executableName: "pop-harness",
            productName: "POP Harness",
            writeAutostartFile: (path, content) => written.push({ path, content }),
            removeAutostartFile: () => undefined,
        });
        expect(result.ok).toBe(true);
        expect(written[0]!.path).toBe("/home/test/xdg-config/autostart/pop-harness.desktop");
        expect(written[0]!.content).toContain("Exec=/opt/pop-harness/pop-harness --background");
    });

    it("removes the autostart entry when disabled", () => {
        const removed: string[] = [];
        const result = applyLoginItem({
            platform: "linux",
            enabled: false,
            homeDir: "/home/test",
            env: {},
            executablePath: "/opt/pop-harness/pop-harness",
            executableName: "pop-harness",
            productName: "POP Harness",
            writeAutostartFile: () => undefined,
            removeAutostartFile: (path) => removed.push(path),
        });
        expect(result.ok).toBe(true);
        expect(removed).toEqual(["/home/test/.config/autostart/pop-harness.desktop"]);
        if (result.ok) {
            expect(result.autostartPath).toBe("/home/test/.config/autostart/pop-harness.desktop");
        }
    });

    it("reports exec_unavailable when no exec path exists", () => {
        const result = applyLoginItem({
            platform: "linux",
            enabled: true,
            homeDir: "/home/test",
            env: {},
            executablePath: "  ",
            executableName: "pop-harness",
            productName: "POP Harness",
            writeAutostartFile: () => undefined,
            removeAutostartFile: () => undefined,
        });
        expect(result.ok).toBe(false);
        if (!result.ok) {
            expect(result.code).toBe("exec_unavailable");
        }
    });

    it("reports unsupported_platform outside linux, darwin and win32", () => {
        const result = applyLoginItem({
            platform: "freebsd",
            enabled: true,
            homeDir: "/home/test",
            env: {},
            executablePath: "/usr/local/bin/pop-harness",
            executableName: "pop-harness",
            productName: "POP Harness",
        });
        expect(result.ok).toBe(false);
        if (!result.ok) {
            expect(result.code).toBe("unsupported_platform");
        }
    });
});

describe("autostart helpers", () => {
    it("prefers APPIMAGE over the executable path", () => {
        expect(
            resolveBackgroundExecPath({
                env: { APPIMAGE: "/home/test/app.AppImage" },
                executablePath: "/usr/bin/pop-harness",
            }),
        ).toBe("/home/test/app.AppImage");
        expect(resolveBackgroundExecPath({ env: { APPIMAGE: " " }, executablePath: "/usr/bin/pop-harness" })).toBe(
            "/usr/bin/pop-harness",
        );
        expect(resolveBackgroundExecPath({ env: {}, executablePath: "" })).toBeNull();
    });

    it("builds the autostart path from the executable name", () => {
        expect(
            autostartFilePath({
                platform: "linux",
                homeDir: "/home/test",
                env: {},
                executableName: "pop-harness",
            }),
        ).toBe("/home/test/.config/autostart/pop-harness.desktop");
    });

    it("quotes desktop exec values with spaces or shell characters", () => {
        expect(quoteDesktopExecValue("/opt/pop-harness/pop-harness")).toBe("/opt/pop-harness/pop-harness");
        expect(quoteDesktopExecValue("/home/test/My Apps/pop-harness")).toBe('"/home/test/My Apps/pop-harness"');
        expect(quoteDesktopExecValue("/home/test/$weird/pop-harness")).toBe('"/home/test/\\$weird/pop-harness"');
    });

    it("renders a complete desktop entry", () => {
        const entry = renderAutostartDesktopEntry({
            productName: "POP Harness",
            execPath: "/home/test/Applications/pop-harness.AppImage",
        });
        expect(entry).toContain("[Desktop Entry]\nType=Application\n");
        expect(entry).toContain("Exec=/home/test/Applications/pop-harness.AppImage --background\n");
    });
});

describe("BackgroundMode", () => {
    function setup(input: { serverKind: "local" | "remote" | null; keepRunning: boolean; serverActive: boolean; hasWindow: boolean }) {
        const calls = {
            hide: 0,
            present: 0,
            reopen: 0,
            tray: [] as boolean[],
        };
        const mode = new BackgroundMode({
            getServerKind: () => input.serverKind,
            isKeepRunning: () => input.keepRunning,
            isServerActive: () => input.serverActive,
            hideWindow: () => {
                calls.hide += 1;
            },
            presentWindow: () => {
                calls.present += 1;
            },
            reopenWindow: () => {
                calls.reopen += 1;
            },
            hasWindow: () => input.hasWindow,
            syncTray: (visible) => calls.tray.push(visible),
        });
        return { calls, mode };
    }

    it("hides the window and shows the tray on close with keepRunning", () => {
        const { calls, mode } = setup({ serverKind: "local", keepRunning: true, serverActive: true, hasWindow: true });
        expect(mode.closeInterceptor()).toBe(true);
        expect(calls.hide).toBe(1);
        expect(mode.isBackgrounded()).toBe(true);
        expect(calls.tray).toEqual([true]);
    });

    it("lets the close proceed without keepRunning or an active local server", () => {
        const off = setup({ serverKind: "local", keepRunning: false, serverActive: true, hasWindow: true });
        expect(off.mode.closeInterceptor()).toBe(false);
        expect(off.calls.hide).toBe(0);
        const remote = setup({ serverKind: "remote", keepRunning: true, serverActive: true, hasWindow: true });
        expect(remote.mode.closeInterceptor()).toBe(false);
        const stopped = setup({ serverKind: "local", keepRunning: true, serverActive: false, hasWindow: true });
        expect(stopped.mode.closeInterceptor()).toBe(false);
    });

    it("presents the existing window on activate and second instance", () => {
        const { calls, mode } = setup({ serverKind: "local", keepRunning: true, serverActive: true, hasWindow: true });
        mode.closeInterceptor();
        mode.handleActivate();
        expect(calls.present).toBe(1);
        expect(calls.reopen).toBe(0);
        expect(mode.isBackgrounded()).toBe(false);
        mode.handleSecondInstance();
        expect(calls.present).toBe(2);
    });

    it("reopens the window on activate when none exists", () => {
        const { calls, mode } = setup({ serverKind: "local", keepRunning: true, serverActive: true, hasWindow: false });
        mode.handleActivate();
        expect(calls.present).toBe(0);
        expect(calls.reopen).toBe(1);
    });

    it("keeps the tray visible while the server is active and hides it when stopped in foreground", () => {
        const active = setup({ serverKind: "local", keepRunning: true, serverActive: true, hasWindow: true });
        active.mode.presentOrReopen();
        expect(active.calls.tray).toEqual([true]);
        const stopped = setup({ serverKind: "local", keepRunning: true, serverActive: false, hasWindow: true });
        stopped.mode.presentOrReopen();
        expect(stopped.calls.tray).toEqual([false]);
    });
});
