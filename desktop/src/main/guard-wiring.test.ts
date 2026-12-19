import { describe, expect, it } from "vitest";
import {
    GuardInstaller,
    installSessionGuards,
    openExternalSafely,
    type NavigableEvent,
    type PermissionSession,
    type WindowOpenHandlerResult,
} from "./guard-wiring.js";
import type { GuardContext } from "./guards.js";

class FakeGuardTarget {
    readonly listeners = new Map<string, Array<(...args: unknown[]) => void>>();
    windowOpenHandler: ((details: { url: string }) => WindowOpenHandlerResult) | null = null;
    currentUrl = "http://127.0.0.1:43123/agents";

    getURL(): string {
        return this.currentUrl;
    }

    on(event: string, listener: (...args: unknown[]) => void): unknown {
        const list = this.listeners.get(event) ?? [];
        list.push(listener);
        this.listeners.set(event, list);
        return this;
    }

    setWindowOpenHandler(handler: (details: { url: string }) => WindowOpenHandlerResult): void {
        this.windowOpenHandler = handler;
    }

    emit(event: string, ...args: unknown[]): void {
        for (const listener of this.listeners.get(event) ?? []) {
            listener(...args);
        }
    }

    open(url: string): WindowOpenHandlerResult {
        if (this.windowOpenHandler === null) {
            throw new Error("no handler");
        }
        return this.windowOpenHandler({ url });
    }
}

function makeEvent(url: string, isMainFrame = true): NavigableEvent & { prevented: boolean } {
    const event = {
        prevented: false,
        url,
        isMainFrame,
        preventDefault() {
            event.prevented = true;
        },
    };
    return event;
}

const context: GuardContext = {
    serverOrigin: "http://127.0.0.1:43123",
    loginOrigin: "https://auth.example.com",
    appOrigin: "app://local",
};

function setup(initialContext: GuardContext = context) {
    let current = initialContext;
    const opened: string[] = [];
    const installer = new GuardInstaller({
        getContext: () => current,
        openExternal: (url) => {
            opened.push(url);
        },
        popupBackgroundColor: () => "#151719",
    });
    return {
        installer,
        opened,
        setContext(next: GuardContext) {
            current = next;
        },
    };
}

describe("GuardInstaller navigation", () => {
    it("allows internal pages in the local window and blocks server navigation there", () => {
        const { installer, opened } = setup();
        const target = new FakeGuardTarget();
        installer.install(target);
        installer.markLocal(target);
        const appEvent = makeEvent("app://local/connect.html");
        target.emit("will-navigate", appEvent);
        expect(appEvent.prevented).toBe(false);
        expect(opened).toEqual([]);
        const serverEvent = makeEvent("http://127.0.0.1:43123/");
        target.emit("will-navigate", serverEvent);
        expect(serverEvent.prevented).toBe(true);
        expect(opened).toEqual([]);
    });

    it("allows the server origin in remote content and blocks the app origin", () => {
        const { installer, opened } = setup();
        const target = new FakeGuardTarget();
        installer.install(target);
        const serverEvent = makeEvent("http://127.0.0.1:43123/agents");
        target.emit("will-navigate", serverEvent);
        expect(serverEvent.prevented).toBe(false);
        const appEvent = makeEvent("app://local/connect.html");
        target.emit("will-navigate", appEvent);
        expect(appEvent.prevented).toBe(true);
        expect(opened).toEqual([]);
    });

    it("opens foreign http(s), mailto and tel externally on main-frame navigation", () => {
        const { installer, opened } = setup();
        const target = new FakeGuardTarget();
        installer.install(target);
        const https = makeEvent("https://docs.example.org/help");
        target.emit("will-navigate", https);
        expect(https.prevented).toBe(true);
        const mail = makeEvent("mailto:help@example.com");
        target.emit("will-redirect", mail);
        expect(mail.prevented).toBe(true);
        expect(opened).toEqual(["https://docs.example.org/help", "mailto:help@example.com"]);
    });

    it("blocks dangerous schemes without opening anything", () => {
        const { installer, opened } = setup();
        const target = new FakeGuardTarget();
        installer.install(target);
        for (const url of [
            "javascript:alert(1)",
            "data:text/html,hello",
            "file:///etc/passwd",
            "about:blank",
            "blob:http://127.0.0.1:43123/uuid",
        ]) {
            const event = makeEvent(url);
            target.emit("will-frame-navigate", event);
            expect(event.prevented).toBe(true);
        }
        expect(opened).toEqual([]);
    });

    it("handles subframe navigations from will-frame-navigate without opening external", () => {
        const { installer, opened } = setup();
        const target = new FakeGuardTarget();
        installer.install(target);
        const foreignFrame = makeEvent("https://evil.example/frame", false);
        target.emit("will-frame-navigate", foreignFrame);
        expect(foreignFrame.prevented).toBe(true);
        expect(opened).toEqual([]);
        const serverFrame = makeEvent("http://127.0.0.1:43123/embed", false);
        target.emit("will-frame-navigate", serverFrame);
        expect(serverFrame.prevented).toBe(false);
    });

    it("uses legacy listener arguments when the event lacks url and frame flags", () => {
        const { installer, opened } = setup();
        const target = new FakeGuardTarget();
        installer.install(target);
        const raw = {
            prevented: false,
            preventDefault() {
                raw.prevented = true;
            },
        };
        target.emit("will-navigate", raw as unknown as NavigableEvent, "https://docs.example.org/legacy", false);
        expect(raw.prevented).toBe(true);
        expect(opened).toEqual(["https://docs.example.org/legacy"]);
    });

    it("always blocks webview attachment", () => {
        const { installer } = setup();
        const target = new FakeGuardTarget();
        installer.install(target);
        let prevented = false;
        target.emit("will-attach-webview", {
            preventDefault() {
                prevented = true;
            },
        });
        expect(prevented).toBe(true);
    });

    it("updates decisions when the server context changes", () => {
        const { installer, opened, setContext } = setup();
        const target = new FakeGuardTarget();
        installer.install(target);
        const first = makeEvent("http://127.0.0.1:43123/");
        target.emit("will-navigate", first);
        expect(first.prevented).toBe(false);
        setContext({ ...context, serverOrigin: "https://new.example.com" });
        const second = makeEvent("http://127.0.0.1:43123/");
        target.emit("will-navigate", second);
        expect(second.prevented).toBe(true);
        expect(opened).toEqual(["http://127.0.0.1:43123/"]);
    });

    it("deduplicates external opens triggered by paired navigation events", () => {
        const { installer, opened } = setup();
        const target = new FakeGuardTarget();
        installer.install(target);
        target.emit("will-navigate", makeEvent("https://docs.example.org/help"));
        target.emit("will-frame-navigate", makeEvent("https://docs.example.org/help"));
        expect(opened).toEqual(["https://docs.example.org/help"]);
    });
});

describe("GuardInstaller window open", () => {
    it("allows same-origin blob popups from the server opener with hardened options and no preload", () => {
        const { installer, opened } = setup();
        const target = new FakeGuardTarget();
        target.currentUrl = "http://127.0.0.1:43123/agents";
        installer.install(target);
        const result = target.open("blob:http://127.0.0.1:43123/download");
        expect(result.action).toBe("allow");
        if (result.action === "allow") {
            const prefs = result.overrideBrowserWindowOptions?.webPreferences;
            expect(prefs).toBeDefined();
            expect(prefs?.contextIsolation).toBe(true);
            expect(prefs?.nodeIntegration).toBe(false);
            expect(prefs?.sandbox).toBe(true);
            expect(prefs?.webviewTag).toBe(false);
            expect(prefs?.navigateOnDragDrop).toBe(false);
            expect("preload" in (prefs ?? {})).toBe(false);
            expect(result.overrideBrowserWindowOptions?.backgroundColor).toBe("#151719");
        }
        expect(opened).toEqual([]);
    });

    it("denies same-origin blob popups when the opener is not the server origin", () => {
        const { installer, opened } = setup();
        for (const opener of ["https://auth.example.com/login", "app://local/connect.html", "https://evil.example/", ""]) {
            const target = new FakeGuardTarget();
            target.currentUrl = opener;
            installer.install(target);
            expect(target.open("blob:http://127.0.0.1:43123/download").action).toBe("deny");
        }
        expect(opened).toEqual([]);
    });

    it("denies login-origin and app-origin blob popups even from the server opener", () => {
        const { installer, opened } = setup();
        const target = new FakeGuardTarget();
        target.currentUrl = "http://127.0.0.1:43123/agents";
        installer.install(target);
        expect(target.open("blob:https://auth.example.com/download").action).toBe("deny");
        expect(target.open("blob:app://local/download").action).toBe("deny");
        expect(target.open("blob:https://evil.example/download").action).toBe("deny");
        expect(opened).toEqual([]);
    });

    it("externalizes allowed links and denies ordinary in-app popups", () => {
        const { installer, opened } = setup();
        const target = new FakeGuardTarget();
        installer.install(target);
        expect(target.open("http://127.0.0.1:43123/agents").action).toBe("deny");
        expect(target.open("https://auth.example.com/authorize").action).toBe("deny");
        expect(target.open("https://docs.example.org/help").action).toBe("deny");
        expect(target.open("mailto:help@example.com").action).toBe("deny");
        expect(target.open("tel:+5511999999999").action).toBe("deny");
        expect(opened).toEqual([
            "http://127.0.0.1:43123/agents",
            "https://auth.example.com/authorize",
            "https://docs.example.org/help",
            "mailto:help@example.com",
            "tel:+5511999999999",
        ]);
    });

    it("denies dangerous schemes in window.open", () => {
        const { installer, opened } = setup();
        const target = new FakeGuardTarget();
        installer.install(target);
        for (const url of ["javascript:alert(1)", "data:text/html,x", "file:///etc/passwd", "about:blank"]) {
            expect(target.open(url).action).toBe("deny");
        }
        expect(opened).toEqual([]);
    });
});

describe("openExternalSafely", () => {
    it("forwards only allowed external URLs and swallows rejections", async () => {
        const seen: string[] = [];
        expect(openExternalSafely((url) => {
            seen.push(url);
        }, "https://example.com")).toBe(true);
        expect(openExternalSafely((url) => {
            seen.push(url);
        }, "javascript:alert(1)")).toBe(false);
        expect(openExternalSafely((url) => {
            seen.push(url);
        }, "file:///etc/passwd")).toBe(false);
        expect(seen).toEqual(["https://example.com"]);
        expect(openExternalSafely(() => Promise.reject(new Error("no opener")), "https://example.com")).toBe(true);
        await Promise.resolve();
    });
});

describe("installSessionGuards", () => {
    function setupSession() {
        let requestHandler: Parameters<PermissionSession["setPermissionRequestHandler"]>[0] | null = null;
        let checkHandler: Parameters<PermissionSession["setPermissionCheckHandler"]>[0] | null = null;
        let deviceHandler: ((details: unknown) => boolean) | null = null;
        const session: PermissionSession = {
            setDevicePermissionHandler(handler) {
                deviceHandler = handler;
            },
            setPermissionRequestHandler(handler) {
                requestHandler = handler;
            },
            setPermissionCheckHandler(handler) {
                checkHandler = handler;
            },
        };
        installSessionGuards(session, { getContext: () => context });
        return { request: () => requestHandler!, check: () => checkHandler!, device: () => deviceHandler! };
    }

    it("grants allowlisted permissions only from the server origin", () => {
        const { request } = setupSession();
        let granted: boolean | null = null;
        request()(
            { getURL: () => "http://127.0.0.1:43123/agents" },
            "notifications",
            (value) => {
                granted = value;
            },
            { requestingUrl: "http://127.0.0.1:43123/agents" },
        );
        expect(granted).toBe(true);
        request()(
            { getURL: () => "https://evil.example/" },
            "notifications",
            (value) => {
                granted = value;
            },
            { requestingUrl: "https://evil.example/" },
        );
        expect(granted).toBe(false);
        request()(
            { getURL: () => "http://127.0.0.1:43123/" },
            "media",
            (value) => {
                granted = value;
            },
            { requestingUrl: "http://127.0.0.1:43123/" },
        );
        expect(granted).toBe(false);
    });

    it("fails closed when details omit requestingUrl", () => {
        const { request } = setupSession();
        let granted: boolean | null = null;
        request()(
            { getURL: () => "http://127.0.0.1:43123/" },
            "clipboard-read",
            (value) => {
                granted = value;
            },
            {},
        );
        expect(granted).toBe(false);
        request()(
            { getURL: () => "http://127.0.0.1:43123/" },
            "notifications",
            (value) => {
                granted = value;
            },
            { requestingUrl: "" },
        );
        expect(granted).toBe(false);
    });

    it("denies every device permission", () => {
        const { device } = setupSession();
        expect(device()({ deviceType: "hid" })).toBe(false);
        expect(device()({ deviceType: "serial" })).toBe(false);
        expect(device()({ deviceType: "usb" })).toBe(false);
    });

    it("checks permissions using the requesting origin", () => {
        const { check } = setupSession();
        expect(check()(null, "fullscreen", "http://127.0.0.1:43123", {})).toBe(true);
        expect(check()(null, "fullscreen", "app://local", {})).toBe(false);
        expect(check()(null, "geolocation", "http://127.0.0.1:43123", {})).toBe(false);
        expect(check()(null, "notifications", "https://auth.example.com", {})).toBe(false);
    });
});
