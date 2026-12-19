import { describe, expect, it } from "vitest";
import {
    browserHint,
    capabilityFromSnapshot,
    detectCapability,
    readCapabilitySnapshot,
    readConsoleHost,
    type CapabilitySnapshot,
} from "./capability";

const CHROME_UA =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";
const FIREFOX_UA = "Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0";
const ZEN_UA =
    "Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0 Zen/1.0";
const SAFARI_UA =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_5) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Safari/605.1.15";
const IOS_UA =
    "Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Mobile/15E148 Safari/604.1";

function snapshot(overrides: Partial<CapabilitySnapshot> = {}): CapabilitySnapshot {
    return {
        bridge: false,
        secureContext: true,
        notification: true,
        serviceWorker: true,
        pushManager: true,
        pushEnabled: true,
        userAgent: CHROME_UA,
        brave: false,
        ios: false,
        standalone: false,
        ...overrides,
    };
}

describe("capability states", () => {
    it("is push when notifications, service worker and push manager exist in a secure context", () => {
        expect(capabilityFromSnapshot(snapshot())).toEqual({ state: "push", hint: "chromium" });
    });

    it("is insecure outside a secure context", () => {
        expect(capabilityFromSnapshot(snapshot({ secureContext: false })).state).toBe("insecure");
    });

    it("is unsupported when Notification is missing", () => {
        expect(
            capabilityFromSnapshot(snapshot({ notification: false })).state,
        ).toBe("unsupported");
    });

    it("is page-only without a service worker", () => {
        expect(capabilityFromSnapshot(snapshot({ serviceWorker: false })).state).toBe("page-only");
    });

    it("is page-only without PushManager", () => {
        expect(capabilityFromSnapshot(snapshot({ pushManager: false })).state).toBe("page-only");
    });

    it("is page-only when the server has no push key", () => {
        expect(capabilityFromSnapshot(snapshot({ pushEnabled: false })).state).toBe("page-only");
    });

    it("is desktop-app when the bridge is present, even outside a secure context", () => {
        expect(
            capabilityFromSnapshot(
                snapshot({ bridge: true, secureContext: false, notification: false }),
            ),
        ).toEqual({ state: "desktop-app", hint: "chromium" });
    });

    it("keeps the desktop-app state ahead of page-only", () => {
        expect(
            capabilityFromSnapshot(snapshot({ bridge: true, pushManager: false })).state,
        ).toBe("desktop-app");
    });
});

describe("browser hints", () => {
    it("recognises Brave from the browser flag or the user agent", () => {
        expect(browserHint(snapshot({ brave: true }))).toBe("brave");
        expect(
            browserHint(
                snapshot({
                    userAgent: `${CHROME_UA} Brave/126`,
                }),
            ),
        ).toBe("brave");
    });

    it("recognises Firefox and Zen as firefox", () => {
        expect(browserHint(snapshot({ userAgent: FIREFOX_UA }))).toBe("firefox");
        expect(browserHint(snapshot({ userAgent: ZEN_UA }))).toBe("firefox");
    });

    it("recognises Safari", () => {
        expect(browserHint(snapshot({ userAgent: SAFARI_UA }))).toBe("safari");
    });

    it("recognises iOS browsers that are not installed as a web app", () => {
        const iosSnapshot = snapshot({
            userAgent: IOS_UA,
            ios: true,
            standalone: false,
            notification: false,
        });
        expect(browserHint(iosSnapshot)).toBe("ios-browser");
        expect(capabilityFromSnapshot(iosSnapshot)).toEqual({
            state: "unsupported",
            hint: "ios-browser",
        });
    });

    it("treats an installed iOS web app as Safari", () => {
        const installed = snapshot({
            userAgent: IOS_UA,
            ios: true,
            standalone: true,
            notification: true,
            serviceWorker: true,
            pushManager: true,
        });
        expect(browserHint(installed)).toBe("safari");
        expect(capabilityFromSnapshot(installed)).toEqual({ state: "push", hint: "safari" });
    });
});

describe("reading the browser environment", () => {
    it("detects a console host bridge only when notify is callable", () => {
        const host = {
            version: 1 as const,
            isSupported: async () => true,
            notify: async () => true,
            onActivate: () => () => undefined,
        };
        expect(readConsoleHost({ consoleHost: host })).toBe(host);
        expect(readConsoleHost({ consoleHost: { version: 1 } })).toBeNull();
        expect(readConsoleHost({})).toBeNull();
    });

    it("reads the bridge, secure context and browser facts from the scope", () => {
        const host = {
            version: 1 as const,
            isSupported: async () => true,
            notify: async () => true,
            onActivate: () => () => undefined,
        };
        const facts = readCapabilitySnapshot({
            consoleHost: host,
            isSecureContext: false,
            Notification: function Notification() {},
            PushManager: function PushManager() {},
            navigator: {
                userAgent: IOS_UA,
                serviceWorker: {},
            },
            matchMedia: () => ({ matches: true }),
        });
        expect(facts).toMatchObject({
            bridge: true,
            secureContext: false,
            notification: true,
            serviceWorker: true,
            pushManager: true,
            ios: true,
            standalone: true,
        });
        expect(capabilityFromSnapshot(facts).state).toBe("desktop-app");
    });

    it("reads iPad desktop-mode touch points as iOS", () => {
        const facts = readCapabilitySnapshot({
            Notification: function Notification() {},
            navigator: {
                userAgent: SAFARI_UA,
                platform: "MacIntel",
                maxTouchPoints: 5,
            },
        });
        expect(facts.ios).toBe(true);
        expect(facts.standalone).toBe(false);
        expect(browserHint(facts)).toBe("ios-browser");
    });

    it("detectCapability applies the server push flag", () => {
        const scope = {
            isSecureContext: true,
            Notification: function Notification() {},
            PushManager: function PushManager() {},
            navigator: { userAgent: CHROME_UA, serviceWorker: {} },
        };
        expect(detectCapability(true, scope)).toEqual({ state: "push", hint: "chromium" });
        expect(detectCapability(false, scope)).toEqual({ state: "page-only", hint: "chromium" });
    });
});
