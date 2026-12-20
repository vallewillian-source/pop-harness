import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import {
    SETTINGS_SCHEMA,
    SettingsStore,
    defaultLocalSettings,
    emptySettings,
    parseSettings,
    type Settings,
} from "./settings-store.js";

const tempDirs: string[] = [];

function makeTempDir(): string {
    const dir = mkdtempSync(join(tmpdir(), "poph-settings-"));
    tempDirs.push(dir);
    return dir;
}

afterEach(() => {
    for (const dir of tempDirs.splice(0)) {
        rmSync(dir, { recursive: true, force: true });
    }
});

const validSettings: Settings = {
    schema: 2,
    server: "http://127.0.0.1:43123",
    serverKind: "remote",
    window: {
        bounds: { x: 10, y: 20, width: 1200, height: 800 },
        maximized: false,
    },
    local: { startAtLogin: true, keepRunning: true },
};

const legacySettings = {
    schema: 1,
    server: "http://127.0.0.1:43123",
    window: {
        bounds: { x: 10, y: 20, width: 1200, height: 800 },
        maximized: false,
    },
};

describe("parseSettings", () => {
    it("accepts a valid schema 2 settings document", () => {
        expect(parseSettings(validSettings)).toEqual(validSettings);
    });

    it("accepts null server, null kind and null bounds", () => {
        const value = {
            schema: 2,
            server: null,
            serverKind: null,
            window: { bounds: null, maximized: true },
            local: { startAtLogin: false, keepRunning: false },
        };
        expect(parseSettings(value)).toEqual(value);
    });

    it("accepts a local kind with a loopback origin", () => {
        const value = {
            schema: 2,
            server: "http://127.0.0.1:7480",
            serverKind: "local",
            window: { bounds: null, maximized: false },
            local: { startAtLogin: false, keepRunning: true },
        };
        expect(parseSettings(value)).toEqual(value);
    });

    it("migrates a schema 1 document with a remote server", () => {
        expect(parseSettings(legacySettings)).toEqual({
            schema: 2,
            server: "http://127.0.0.1:43123",
            serverKind: "remote",
            window: legacySettings.window,
            local: defaultLocalSettings(),
        });
    });

    it("migrates a schema 1 document without a server to a null kind", () => {
        const value = { schema: 1, server: null, window: { bounds: null, maximized: true } };
        expect(parseSettings(value)).toEqual({
            schema: 2,
            server: null,
            serverKind: null,
            window: { bounds: null, maximized: true },
            local: defaultLocalSettings(),
        });
    });

    it("uses schema 2 as the current schema", () => {
        expect(SETTINGS_SCHEMA).toBe(2);
        expect(emptySettings()).toEqual({
            schema: 2,
            server: null,
            serverKind: null,
            window: { bounds: null, maximized: false },
            local: { startAtLogin: false, keepRunning: false },
        });
    });

    it.each([
        null,
        [],
        "settings",
        { ...validSettings, schema: 3 },
        { ...validSettings, extra: true },
        { ...validSettings, server: "not a url" },
        { ...validSettings, server: "http://127.0.0.1:43123/path" },
        { ...validSettings, server: 42 },
        { ...validSettings, serverKind: "other" },
        { ...validSettings, server: null, serverKind: "remote" },
        { ...validSettings, serverKind: null },
        { ...validSettings, window: null },
        { ...validSettings, window: { bounds: null } },
        { ...validSettings, window: { bounds: null, maximized: "yes" } },
        { ...validSettings, window: { bounds: { x: 0, y: 0, width: 0, height: 100 }, maximized: false } },
        { ...validSettings, window: { bounds: { x: Number.POSITIVE_INFINITY, y: 0, width: 100, height: 100 }, maximized: false } },
        { ...validSettings, window: { bounds: { x: 0, y: 0, width: 100, height: 100, extra: 1 }, maximized: false } },
        { ...validSettings, local: null },
        { ...validSettings, local: { startAtLogin: true } },
        { ...validSettings, local: { startAtLogin: "yes", keepRunning: true } },
        { ...validSettings, local: { startAtLogin: true, keepRunning: true, extra: true } },
        { schema: 1, server: "ftp://bad", window: null },
        { schema: 1, server: "http://127.0.0.1:43123", window: { bounds: null, maximized: false }, extra: true },
    ])("rejects invalid settings %p", (input) => {
        expect(parseSettings(input)).toBeNull();
    });
});

describe("SettingsStore", () => {
    it("returns empty settings when the file is missing", () => {
        const dir = makeTempDir();
        const store = new SettingsStore(join(dir, "settings.json"));
        expect(store.load()).toEqual(emptySettings());
        expect(existsSync(join(dir, "settings.json"))).toBe(false);
    });

    it("writes settings atomically with mode 0600 and no leftover temp files", () => {
        const dir = makeTempDir();
        const filePath = join(dir, "settings.json");
        const store = new SettingsStore(filePath);
        store.load();
        store.setServer("https://harness.example.com");
        const raw = readFileSync(filePath, "utf8");
        expect(JSON.parse(raw)).toEqual({
            schema: SETTINGS_SCHEMA,
            server: "https://harness.example.com",
            serverKind: "remote",
            window: { bounds: null, maximized: false },
            local: { startAtLogin: false, keepRunning: false },
        });
        expect(readdirSync(dir)).toEqual(["settings.json"]);
        if (process.platform !== "win32") {
            expect(statSync(filePath).mode & 0o777).toBe(0o600);
        }
    });

    it("persists window state and server independently", () => {
        const dir = makeTempDir();
        const filePath = join(dir, "settings.json");
        const store = new SettingsStore(filePath);
        store.load();
        store.setServer("http://127.0.0.1:43123");
        store.setWindowState({ bounds: { x: 5, y: 6, width: 1440, height: 900 }, maximized: true });
        const reloaded = new SettingsStore(filePath).load();
        expect(reloaded).toEqual({
            schema: 2,
            server: "http://127.0.0.1:43123",
            serverKind: "remote",
            window: { bounds: { x: 5, y: 6, width: 1440, height: 900 }, maximized: true },
            local: { startAtLogin: false, keepRunning: false },
        });
    });

    it("clears the kind when the server is cleared and preserves local preferences", () => {
        const dir = makeTempDir();
        const filePath = join(dir, "settings.json");
        const store = new SettingsStore(filePath);
        store.load();
        store.setLocalSettings({ startAtLogin: true, keepRunning: true });
        store.setServer("http://127.0.0.1:43123");
        store.setServer(null);
        expect(JSON.parse(readFileSync(filePath, "utf8"))).toEqual({
            schema: 2,
            server: null,
            serverKind: null,
            window: { bounds: null, maximized: false },
            local: { startAtLogin: true, keepRunning: true },
        });
    });

    it("migrates a schema 1 file on load and rewrites it as schema 2", () => {
        const dir = makeTempDir();
        const filePath = join(dir, "settings.json");
        writeFileSync(filePath, JSON.stringify(legacySettings), "utf8");
        const store = new SettingsStore(filePath);
        expect(store.load()).toEqual({
            schema: 2,
            server: "http://127.0.0.1:43123",
            serverKind: "remote",
            window: legacySettings.window,
            local: defaultLocalSettings(),
        });
        expect(JSON.parse(readFileSync(filePath, "utf8"))).toEqual({
            schema: 2,
            server: "http://127.0.0.1:43123",
            serverKind: "remote",
            window: legacySettings.window,
            local: defaultLocalSettings(),
        });
        expect(readdirSync(dir)).toEqual(["settings.json"]);
    });

    it("migrates a schema 1 file without a server to a null kind", () => {
        const dir = makeTempDir();
        const filePath = join(dir, "settings.json");
        writeFileSync(
            filePath,
            JSON.stringify({ schema: 1, server: null, window: { bounds: null, maximized: false } }),
            "utf8",
        );
        const store = new SettingsStore(filePath);
        expect(store.load()).toEqual(emptySettings());
        expect(JSON.parse(readFileSync(filePath, "utf8"))).toEqual(emptySettings());
    });

    it("treats a corrupt file as empty and rewrites it", () => {
        const dir = makeTempDir();
        const filePath = join(dir, "settings.json");
        writeFileSync(filePath, "{ broken", "utf8");
        const store = new SettingsStore(filePath);
        expect(store.load()).toEqual(emptySettings());
        expect(JSON.parse(readFileSync(filePath, "utf8"))).toEqual(emptySettings());
    });

    it("treats an invalid document as empty and rewrites it", () => {
        const dir = makeTempDir();
        const filePath = join(dir, "settings.json");
        writeFileSync(filePath, JSON.stringify({ schema: 1, server: "ftp://bad", window: null }), "utf8");
        const store = new SettingsStore(filePath);
        expect(store.load()).toEqual(emptySettings());
        expect(JSON.parse(readFileSync(filePath, "utf8"))).toEqual(emptySettings());
    });

    it("rejects invalid server origins on write", () => {
        const dir = makeTempDir();
        const store = new SettingsStore(join(dir, "settings.json"));
        store.load();
        expect(() => store.setServer("http://127.0.0.1:43123/console")).toThrow();
        expect(() => store.setServer("ftp://127.0.0.1")).toThrow();
        expect(() => store.setServer("https://example.org:0")).toThrow();
        expect(() => store.setServer("https://example.org/")).toThrow();
    });

    it("rejects invalid local preferences on write", () => {
        const dir = makeTempDir();
        const store = new SettingsStore(join(dir, "settings.json"));
        store.load();
        expect(() =>
            store.setLocalSettings({ startAtLogin: "yes" } as unknown as { startAtLogin: boolean; keepRunning: boolean }),
        ).toThrow();
    });

    it("throws when the settings path cannot be written", () => {
        const dir = makeTempDir();
        const blocker = join(dir, "blocker");
        writeFileSync(blocker, "file", "utf8");
        const store = new SettingsStore(join(blocker, "settings.json"));
        expect(() => store.save(validSettings)).toThrow();
    });
});

describe("SettingsStore.setServerKind", () => {
    it("switches to local and clears the saved remote server", () => {
        const store = new SettingsStore(join(makeTempDir(), "settings.json"));
        store.setServer("http://127.0.0.1:43123");
        const local = store.setServerKind("local");
        expect(local.server).toBeNull();
        expect(local.serverKind).toBe("local");
        expect(store.load()).toEqual(local);
        const cleared = store.setServerKind(null);
        expect(cleared.server).toBeNull();
        expect(cleared.serverKind).toBeNull();
    });

    it("keeps a remote server when switching back to remote", () => {
        const store = new SettingsStore(join(makeTempDir(), "settings.json"));
        store.setServer("http://127.0.0.1:43123");
        const remote = store.setServerKind("remote");
        expect(remote.server).toBe("http://127.0.0.1:43123");
        expect(remote.serverKind).toBe("remote");
    });

    it("leaves the kind empty when remote is chosen without a saved server", () => {
        const store = new SettingsStore(join(makeTempDir(), "settings.json"));
        const remote = store.setServerKind("remote");
        expect(remote.server).toBeNull();
        expect(remote.serverKind).toBeNull();
    });
});
