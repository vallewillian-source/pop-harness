import { describe, expect, it } from "vitest";
import {
    decideNavigation,
    decidePermission,
    decideWindowOpen,
    isAllowedExternalUrl,
    isOfflineFailureTrigger,
    type GuardContext,
    type NavigationDecision,
    type NavigationPolicy,
    type WindowOpenDecision,
} from "./guards.js";

const httpContext: GuardContext = {
    serverOrigin: "http://127.0.0.1:43123",
    loginOrigin: "https://auth.example.com",
    appOrigin: "app://local",
};

const httpsContext: GuardContext = {
    serverOrigin: "https://harness.example.com",
    loginOrigin: "",
    appOrigin: "app://local",
};

type NavigationCase = {
    name: string;
    url: string;
    mainFrame: boolean;
    context: GuardContext;
    policy?: NavigationPolicy;
    expected: NavigationDecision["action"];
};

const navigationCases: NavigationCase[] = [
    { name: "server http origin", url: "http://127.0.0.1:43123/agents?tab=1#top", mainFrame: true, context: httpContext, expected: "allow" },
    { name: "server https origin", url: "https://harness.example.com/admin", mainFrame: true, context: httpsContext, expected: "allow" },
    { name: "login_url origin", url: "https://auth.example.com/login?return=abc", mainFrame: true, context: httpContext, expected: "allow" },
    { name: "app origin connect page", url: "app://local/connect.html", mainFrame: true, context: httpContext, expected: "allow" },
    { name: "app origin offline page with fragment", url: "app://local/offline.html#retry", mainFrame: true, context: httpContext, expected: "allow" },
    { name: "foreign https main frame goes external", url: "https://docs.example.org/help", mainFrame: true, context: httpContext, expected: "external" },
    { name: "foreign http main frame goes external", url: "http://docs.example.org/help", mainFrame: true, context: httpContext, expected: "external" },
    { name: "foreign subframe denied", url: "https://docs.example.org/frame", mainFrame: false, context: httpContext, expected: "deny" },
    { name: "mailto main frame goes external", url: "mailto:help@example.com", mainFrame: true, context: httpContext, expected: "external" },
    { name: "tel main frame goes external", url: "tel:+5511999999999", mainFrame: true, context: httpContext, expected: "external" },
    { name: "mailto subframe denied", url: "mailto:help@example.com", mainFrame: false, context: httpContext, expected: "deny" },
    { name: "javascript scheme denied", url: "javascript:alert(1)", mainFrame: true, context: httpContext, expected: "deny" },
    { name: "data scheme denied", url: "data:text/html,<script>alert(1)</script>", mainFrame: true, context: httpContext, expected: "deny" },
    { name: "file scheme denied", url: "file:///etc/passwd", mainFrame: true, context: httpContext, expected: "deny" },
    { name: "about blank denied", url: "about:blank", mainFrame: true, context: httpContext, expected: "deny" },
    { name: "same origin blob navigation denied", url: "blob:http://127.0.0.1:43123/uuid", mainFrame: true, context: httpContext, expected: "deny" },
    { name: "cross origin blob navigation denied", url: "blob:https://evil.example/uuid", mainFrame: true, context: httpContext, expected: "deny" },
    { name: "blob null navigation denied", url: "blob:null/uuid", mainFrame: true, context: httpContext, expected: "deny" },
    { name: "chrome scheme denied", url: "chrome://settings", mainFrame: true, context: httpContext, expected: "deny" },
    { name: "devtools scheme denied", url: "devtools://devtools/bundled/inspector.html", mainFrame: true, context: httpContext, expected: "deny" },
    { name: "ftp scheme denied", url: "ftp://files.example.com/file", mainFrame: true, context: httpContext, expected: "deny" },
    { name: "credentials in server origin denied", url: "http://user:pass@127.0.0.1:43123/", mainFrame: true, context: httpContext, expected: "deny" },
    { name: "credentials in login origin denied", url: "https://user:pass@auth.example.com/login", mainFrame: true, context: httpContext, expected: "deny" },
    { name: "app origin in remote policy denied", url: "app://local/connect.html", mainFrame: true, context: httpContext, policy: { allowAppOrigin: false }, expected: "deny" },
    { name: "foreign app host denied", url: "app://other/connect.html", mainFrame: true, context: httpContext, expected: "deny" },
    { name: "server origin in local policy denied", url: "http://127.0.0.1:43123/", mainFrame: true, context: httpContext, policy: { allowServerOrigins: false }, expected: "deny" },
    { name: "app origin in local policy allowed", url: "app://local/connect.html", mainFrame: true, context: httpContext, policy: { allowServerOrigins: false }, expected: "allow" },
    { name: "foreign https external disabled denied", url: "https://docs.example.org", mainFrame: true, context: httpContext, policy: { allowExternalOpen: false }, expected: "deny" },
    { name: "different port on http server external", url: "http://127.0.0.1:18492/", mainFrame: true, context: httpContext, expected: "external" },
    { name: "different scheme same host external", url: "https://127.0.0.1:43123/", mainFrame: true, context: httpContext, expected: "external" },
    { name: "subframe server origin allowed", url: "http://127.0.0.1:43123/embed", mainFrame: false, context: httpContext, expected: "allow" },
    { name: "empty url denied", url: "", mainFrame: true, context: httpContext, expected: "deny" },
    { name: "invalid url denied", url: "not a url", mainFrame: true, context: httpContext, expected: "deny" },
    { name: "unconfigured context server denied external", url: "https://harness.example.com/", mainFrame: true, context: { serverOrigin: null, loginOrigin: null, appOrigin: "app://local" }, expected: "external" },
];

type WindowOpenCase = {
    name: string;
    url: string;
    context: GuardContext;
    openerUrl?: string | null;
    expected: WindowOpenDecision["action"];
};

const serverOpener = "http://127.0.0.1:43123/agents";

const windowOpenCases: WindowOpenCase[] = [
    { name: "server origin link externalized", url: "http://127.0.0.1:43123/agents", context: httpContext, openerUrl: serverOpener, expected: "external" },
    { name: "login origin link externalized", url: "https://auth.example.com/authorize", context: httpContext, openerUrl: serverOpener, expected: "external" },
    { name: "foreign https external", url: "https://docs.example.org", context: httpContext, openerUrl: serverOpener, expected: "external" },
    { name: "foreign http external", url: "http://docs.example.org", context: httpContext, openerUrl: serverOpener, expected: "external" },
    { name: "mailto external", url: "mailto:help@example.com", context: httpContext, openerUrl: serverOpener, expected: "external" },
    { name: "tel external", url: "tel:+5511999999999", context: httpContext, openerUrl: serverOpener, expected: "external" },
    { name: "server origin blob with server opener allowed", url: "blob:http://127.0.0.1:43123/1234", context: httpContext, openerUrl: serverOpener, expected: "allow" },
    { name: "server origin blob with server subpath opener allowed", url: "blob:http://127.0.0.1:43123/1234", context: httpContext, openerUrl: "http://127.0.0.1:43123/inbox?x=1", expected: "allow" },
    { name: "server origin blob with login opener denied", url: "blob:http://127.0.0.1:43123/1234", context: httpContext, openerUrl: "https://auth.example.com/login", expected: "deny" },
    { name: "server origin blob with app opener denied", url: "blob:http://127.0.0.1:43123/1234", context: httpContext, openerUrl: "app://local/connect.html", expected: "deny" },
    { name: "server origin blob with foreign opener denied", url: "blob:http://127.0.0.1:43123/1234", context: httpContext, openerUrl: "https://evil.example/", expected: "deny" },
    { name: "server origin blob without opener denied", url: "blob:http://127.0.0.1:43123/1234", context: httpContext, openerUrl: null, expected: "deny" },
    { name: "login origin blob with server opener denied", url: "blob:https://auth.example.com/1234", context: httpContext, openerUrl: serverOpener, expected: "deny" },
    { name: "login origin blob with login opener denied", url: "blob:https://auth.example.com/1234", context: httpContext, openerUrl: "https://auth.example.com/login", expected: "deny" },
    { name: "app origin blob with app opener denied", url: "blob:app://local/1234", context: httpContext, openerUrl: "app://local/connect.html", expected: "deny" },
    { name: "cross origin blob denied", url: "blob:https://evil.example/1234", context: httpContext, openerUrl: serverOpener, expected: "deny" },
    { name: "blob null denied", url: "blob:null/1234", context: httpContext, openerUrl: serverOpener, expected: "deny" },
    { name: "blob file denied", url: "blob:file:///etc/passwd", context: httpContext, openerUrl: serverOpener, expected: "deny" },
    { name: "javascript denied", url: "javascript:alert(1)", context: httpContext, openerUrl: serverOpener, expected: "deny" },
    { name: "data denied", url: "data:text/html,hello", context: httpContext, openerUrl: serverOpener, expected: "deny" },
    { name: "file denied", url: "file:///tmp/a.html", context: httpContext, openerUrl: serverOpener, expected: "deny" },
    { name: "about denied", url: "about:blank", context: httpContext, openerUrl: serverOpener, expected: "deny" },
    { name: "credentials denied", url: "http://user:pass@127.0.0.1:43123/", context: httpContext, openerUrl: serverOpener, expected: "deny" },
    { name: "invalid denied", url: "not a url", context: httpContext, openerUrl: serverOpener, expected: "deny" },
];

type PermissionCase = {
    name: string;
    permission: string;
    url: string;
    context: GuardContext;
    expected: boolean;
};

const permissionCases: PermissionCase[] = [
    { name: "notifications from server", permission: "notifications", url: "http://127.0.0.1:43123/agents", context: httpContext, expected: true },
    { name: "clipboard sanitized write from server", permission: "clipboard-sanitized-write", url: "http://127.0.0.1:43123/", context: httpContext, expected: true },
    { name: "clipboard read from server", permission: "clipboard-read", url: "http://127.0.0.1:43123/", context: httpContext, expected: true },
    { name: "fullscreen from server", permission: "fullscreen", url: "http://127.0.0.1:43123/", context: httpContext, expected: true },
    { name: "pointer lock denied", permission: "pointerLock", url: "http://127.0.0.1:43123/", context: httpContext, expected: false },
    { name: "camera media denied", permission: "media", url: "http://127.0.0.1:43123/", context: httpContext, expected: false },
    { name: "microphone denied", permission: "microphone", url: "http://127.0.0.1:43123/", context: httpContext, expected: false },
    { name: "geolocation denied", permission: "geolocation", url: "http://127.0.0.1:43123/", context: httpContext, expected: false },
    { name: "midi denied", permission: "midi", url: "http://127.0.0.1:43123/", context: httpContext, expected: false },
    { name: "midi sysex denied", permission: "midiSysex", url: "http://127.0.0.1:43123/", context: httpContext, expected: false },
    { name: "hid denied", permission: "hid", url: "http://127.0.0.1:43123/", context: httpContext, expected: false },
    { name: "serial denied", permission: "serial", url: "http://127.0.0.1:43123/", context: httpContext, expected: false },
    { name: "usb denied", permission: "usb", url: "http://127.0.0.1:43123/", context: httpContext, expected: false },
    { name: "display capture denied", permission: "display-capture", url: "http://127.0.0.1:43123/", context: httpContext, expected: false },
    { name: "notifications from login origin denied", permission: "notifications", url: "https://auth.example.com/login", context: httpContext, expected: false },
    { name: "notifications from app origin denied", permission: "notifications", url: "app://local/connect.html", context: httpContext, expected: false },
    { name: "notifications from foreign origin denied", permission: "notifications", url: "https://evil.example/", context: httpContext, expected: false },
    { name: "notifications from different port denied", permission: "notifications", url: "http://127.0.0.1:18492/", context: httpContext, expected: false },
    { name: "notifications with empty url denied", permission: "notifications", url: "", context: httpContext, expected: false },
    { name: "notifications without server origin denied", permission: "notifications", url: "http://127.0.0.1:43123/", context: { serverOrigin: null, loginOrigin: null, appOrigin: "app://local" }, expected: false },
];

describe("decideNavigation", () => {
    it("has at least 30 decision cases", () => {
        expect(navigationCases.length + windowOpenCases.length + permissionCases.length).toBeGreaterThanOrEqual(30);
    });

    it.each(navigationCases)("$name", ({ url, mainFrame, context, policy, expected }) => {
        const decision = decideNavigation(url, mainFrame, context, policy);
        expect(decision.action).toBe(expected);
        if (decision.action === "external") {
            expect(decision.url).toBe(url);
        }
    });
});

describe("decideWindowOpen", () => {
    it.each(windowOpenCases)("$name", ({ url, context, openerUrl, expected }) => {
        const decision = decideWindowOpen(url, context, openerUrl ?? null);
        expect(decision.action).toBe(expected);
        if (decision.action === "external") {
            expect(decision.url).toBe(url);
        }
    });
});

describe("decidePermission", () => {
    it.each(permissionCases)("$name", ({ permission, url, context, expected }) => {
        expect(decidePermission(permission, url, context)).toBe(expected);
    });

    it("denies permission requests with credentials in the URL", () => {
        expect(decidePermission("notifications", "http://user:pass@127.0.0.1:43123/", httpContext)).toBe(false);
    });

    it("accepts an origin-only requesting origin from the server", () => {
        expect(decidePermission("notifications", "http://127.0.0.1:43123", httpContext)).toBe(true);
    });
});

describe("isAllowedExternalUrl", () => {
    it.each([
        "https://example.com/help",
        "http://127.0.0.1:43123/path",
        "mailto:help@example.com",
        "tel:+5511999999999",
    ])("allows %s", (url) => {
        expect(isAllowedExternalUrl(url)).toBe(true);
    });

    it.each([
        "javascript:alert(1)",
        "data:text/html,hello",
        "file:///etc/passwd",
        "ftp://example.com/file",
        "about:blank",
        "blob:http://127.0.0.1:43123/uuid",
        "http://user:pass@example.com/",
        "",
        "not a url",
    ])("refuses %s", (url) => {
        expect(isAllowedExternalUrl(url)).toBe(false);
    });
});

describe("isOfflineFailureTrigger", () => {
    it("ignores aborted main-frame loads", () => {
        expect(isOfflineFailureTrigger(-3, true)).toBe(false);
    });

    it("triggers on main-frame failures other than aborted", () => {
        expect(isOfflineFailureTrigger(-105, true)).toBe(true);
        expect(isOfflineFailureTrigger(-102, true)).toBe(true);
    });

    it("ignores subframe failures", () => {
        expect(isOfflineFailureTrigger(-105, false)).toBe(false);
    });
});
