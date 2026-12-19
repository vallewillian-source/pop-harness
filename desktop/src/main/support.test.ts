import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import {
    APP_CONTENT_SECURITY_POLICY,
    APP_ORIGIN,
    appPageFromPathname,
    appPageUrl,
    isAppOriginUrl,
    isAppPageUrl,
} from "./constants.js";
import {
    chooseInitialBounds,
    defaultWindowBounds,
    isBoundsVisible,
    normalizeWindowBounds,
    restoreWindowBounds,
    type Rect,
} from "./geometry.js";
import { resolveLocale } from "./locale.js";
import { loadProfileLogo } from "./logo.js";
import { themeBackgroundColor } from "./theme.js";
import { buildUserAgent, buildUserAgentSuffix } from "./user-agent.js";

const tempDirs: string[] = [];

function makeTempDir(): string {
    const dir = mkdtempSync(join(tmpdir(), "poph-support-"));
    tempDirs.push(dir);
    return dir;
}

afterEach(() => {
    for (const dir of tempDirs.splice(0)) {
        rmSync(dir, { recursive: true, force: true });
    }
});

describe("constants", () => {
    it("defines the internal app origin and pages", () => {
        expect(APP_ORIGIN).toBe("app://local");
        expect(appPageUrl("connect")).toBe("app://local/connect.html");
        expect(appPageUrl("offline")).toBe("app://local/offline.html");
        expect(appPageFromPathname("/connect.html")).toBe("connect");
        expect(appPageFromPathname("/offline.html")).toBe("offline");
        expect(appPageFromPathname("/other.html")).toBeNull();
        expect(isAppPageUrl("app://local/connect.html")).toBe(true);
        expect(isAppPageUrl("app://local/offline.html?x=1")).toBe(true);
        expect(isAppPageUrl("app://local/other.html")).toBe(false);
        expect(isAppOriginUrl("app://local/assets/app.js")).toBe(true);
        expect(isAppOriginUrl("app://other/assets/app.js")).toBe(false);
        expect(APP_CONTENT_SECURITY_POLICY).toContain("connect-src 'none'");
    });
});

describe("resolveLocale", () => {
    it.each([
        ["pt-BR", "pt-BR"],
        ["pt-PT", "pt-BR"],
        ["pt", "pt-BR"],
        ["PT-br", "pt-BR"],
        ["en-US", "en-US"],
        ["es-ES", "en-US"],
        ["", "en-US"],
    ])("maps %p to %p", (input, expected) => {
        expect(resolveLocale(input)).toBe(expected);
    });
});

describe("theme and user agent", () => {
    it("uses the documented dark and light backgrounds", () => {
        expect(themeBackgroundColor(true)).toBe("#151719");
        expect(themeBackgroundColor(false)).toBe("#ffffff");
    });

    it("appends the desktop user agent suffix with version and profile id", () => {
        expect(buildUserAgentSuffix("1.2.3", "pop-harness")).toBe(" PopHarnessDesktop/1.2.3 (pop-harness)");
        expect(buildUserAgent("Chromium/140", "1.2.3", "desktop-test")).toBe(
            "Chromium/140 PopHarnessDesktop/1.2.3 (desktop-test)",
        );
    });
});

describe("loadProfileLogo", () => {
    it("loads icon.png as a data URL", () => {
        const dir = makeTempDir();
        mkdirSync(join(dir, "icons"), { recursive: true });
        writeFileSync(join(dir, "icons", "icon.png"), Buffer.from([1, 2, 3]));
        expect(loadProfileLogo(dir)).toBe("data:image/png;base64,AQID");
    });

    it("falls back to icon.svg", () => {
        const dir = makeTempDir();
        mkdirSync(join(dir, "icons"), { recursive: true });
        writeFileSync(join(dir, "icons", "icon.svg"), "<svg/>");
        expect(loadProfileLogo(dir)).toBe(`data:image/svg+xml;base64,${Buffer.from("<svg/>").toString("base64")}`);
    });

    it("returns null when no icon exists or the read fails", () => {
        const dir = makeTempDir();
        expect(loadProfileLogo(dir)).toBeNull();
        mkdirSync(join(dir, "icons"), { recursive: true });
        writeFileSync(join(dir, "icons", "icon.png"), "");
        expect(loadProfileLogo(dir)).toBeNull();
        expect(
            loadProfileLogo(dir, () => {
                throw new Error("denied");
            }),
        ).toBeNull();
    });

    it("returns null for oversized icons", () => {
        const dir = makeTempDir();
        expect(loadProfileLogo(dir, () => Buffer.alloc(3 * 1024 * 1024, 1))).toBeNull();
    });
});

describe("window geometry", () => {
    const primary: Rect = { x: 0, y: 0, width: 1920, height: 1080 };
    const secondary: Rect = { x: 1920, y: 0, width: 1280, height: 1024 };

    it("normalizes valid bounds and rejects invalid values", () => {
        expect(normalizeWindowBounds({ x: 1, y: 2, width: 1000, height: 700 })).toEqual({
            x: 1,
            y: 2,
            width: 1000,
            height: 700,
        });
        expect(normalizeWindowBounds({ x: 1, y: 2, width: 0, height: 700 })).toBeNull();
        expect(normalizeWindowBounds({ x: Number.POSITIVE_INFINITY, y: 2, width: 1000, height: 700 })).toBeNull();
        expect(normalizeWindowBounds(null)).toBeNull();
        expect(normalizeWindowBounds([])).toBeNull();
    });

    it("restores visible bounds and clamps to the minimum size", () => {
        expect(restoreWindowBounds({ x: 100, y: 100, width: 1200, height: 800 }, [primary])).toEqual({
            x: 100,
            y: 100,
            width: 1200,
            height: 800,
        });
        expect(restoreWindowBounds({ x: 100, y: 100, width: 500, height: 300 }, [primary])).toEqual({
            x: 100,
            y: 100,
            width: 960,
            height: 640,
        });
        expect(restoreWindowBounds({ x: 2000, y: 100, width: 1000, height: 700 }, [primary, secondary])).toEqual({
            x: 2000,
            y: 100,
            width: 1000,
            height: 700,
        });
    });

    it("rejects off-screen and mostly hidden bounds", () => {
        expect(restoreWindowBounds({ x: -5000, y: -5000, width: 1200, height: 800 }, [primary])).toBeNull();
        expect(restoreWindowBounds({ x: 5000, y: 100, width: 1000, height: 700 }, [primary])).toBeNull();
        expect(restoreWindowBounds({ x: -950, y: 100, width: 1000, height: 700 }, [primary])).toBeNull();
        expect(restoreWindowBounds(null, [primary])).toBeNull();
        expect(isBoundsVisible({ x: 0, y: 0, width: 100, height: 50 }, [])).toBe(false);
    });

    it("centers default bounds inside the primary work area and clamps small screens", () => {
        expect(defaultWindowBounds(primary)).toEqual({ x: 240, y: 90, width: 1440, height: 900 });
        expect(defaultWindowBounds({ x: 0, y: 0, width: 1280, height: 720 })).toEqual({
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
        });
        expect(defaultWindowBounds(null)).toEqual({ x: 0, y: 0, width: 1440, height: 900 });
    });

    it("chooses restored bounds when visible and defaults otherwise", () => {
        expect(chooseInitialBounds({ x: 10, y: 10, width: 1000, height: 700 }, [primary], primary)).toEqual({
            x: 10,
            y: 10,
            width: 1000,
            height: 700,
        });
        expect(chooseInitialBounds(null, [primary], primary)).toEqual({ x: 240, y: 90, width: 1440, height: 900 });
    });
});
