import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import {
    loadProductProfile,
    parsePopServerDataArg,
    parsePopUserDataArg,
    resolveProductPath,
} from "./product-loader.js";

const validProfile = {
    schema: 1,
    id: "pop-harness",
    appId: "io.github.vallewillian-source.popharness",
    productName: "POP Harness",
    executableName: "pop-harness",
    description: "POP Harness Console desktop app",
    linuxCategory: "Network",
    server: { mode: "prompt" },
};

const tempDirs: string[] = [];

function makeTempDir(): string {
    const dir = mkdtempSync(join(tmpdir(), "poph-product-"));
    tempDirs.push(dir);
    return dir;
}

function writeProfile(dir: string, contents: string): string {
    mkdirSync(dir, { recursive: true });
    const path = join(dir, "product.json");
    writeFileSync(path, contents, "utf8");
    return path;
}

afterEach(() => {
    for (const dir of tempDirs.splice(0)) {
        rmSync(dir, { recursive: true, force: true });
    }
});

describe("resolveProductPath", () => {
    it("uses resourcesPath/product.json when packaged", () => {
        const result = resolveProductPath(["--pop-product", "/ignored"], {
            isPackaged: true,
            resourcesPath: "/opt/app/resources",
        });
        expect(result).toEqual({
            ok: true,
            path: join("/opt/app/resources", "product.json"),
            profileDir: "/opt/app/resources",
        });
    });

    it("requires --pop-product in development", () => {
        const result = resolveProductPath(["electron", "."], { isPackaged: false, resourcesPath: "/resources" });
        expect(result.ok).toBe(false);
        if (!result.ok) {
            expect(result.code).toBe("missing_product_arg");
        }
    });

    it("ignores --pop-product when packaged", () => {
        const result = resolveProductPath(["--pop-product", "/tmp/other"], {
            isPackaged: true,
            resourcesPath: "/opt/app/resources",
        });
        expect(result).toEqual({
            ok: true,
            path: join("/opt/app/resources", "product.json"),
            profileDir: "/opt/app/resources",
        });
    });

    it("accepts --pop-product=<dir>", () => {
        const result = resolveProductPath(["--pop-product=/tmp/profile"], {
            isPackaged: false,
            resourcesPath: "/resources",
        });
        expect(result.ok).toBe(true);
        if (result.ok) {
            expect(result.profileDir).toBe("/tmp/profile");
            expect(result.path).toBe(join("/tmp/profile", "product.json"));
        }
    });

    it("rejects an empty --pop-product value", () => {
        const result = resolveProductPath(["--pop-product", ""], {
            isPackaged: false,
            resourcesPath: "/resources",
        });
        expect(result.ok).toBe(false);
        if (!result.ok) {
            expect(result.code).toBe("empty_product_dir");
        }
    });
});

describe("loadProductProfile", () => {
    it("loads a valid prompt profile", () => {
        const dir = makeTempDir();
        const path = writeProfile(dir, JSON.stringify(validProfile));
        const result = loadProductProfile({
            argv: ["--pop-product", dir],
            isPackaged: false,
            resourcesPath: "/unused",
        });
        expect(result.ok).toBe(true);
        if (result.ok) {
            expect(result.profile).toEqual(validProfile);
            expect(result.profileDir).toBe(dir);
            expect(result.sourcePath).toBe(path);
        }
    });

    it("loads a valid fixed profile from packaged resources", () => {
        const dir = makeTempDir();
        const fixed = { ...validProfile, server: { mode: "fixed", url: "http://127.0.0.1:43123" } };
        writeProfile(dir, JSON.stringify(fixed));
        const result = loadProductProfile({
            argv: ["pop-harness"],
            isPackaged: true,
            resourcesPath: dir,
        });
        expect(result.ok).toBe(true);
        if (result.ok) {
            expect(result.profile.server).toEqual({ mode: "fixed", url: "http://127.0.0.1:43123" });
        }
    });

    it("reports a missing profile file", () => {
        const dir = makeTempDir();
        const result = loadProductProfile({
            argv: ["--pop-product", dir],
            isPackaged: false,
            resourcesPath: "/unused",
        });
        expect(result.ok).toBe(false);
        if (!result.ok) {
            expect(result.code).toBe("unreadable");
        }
    });

    it("reports invalid JSON", () => {
        const dir = makeTempDir();
        writeProfile(dir, "{ not json");
        const result = loadProductProfile({
            argv: ["--pop-product", dir],
            isPackaged: false,
            resourcesPath: "/unused",
        });
        expect(result.ok).toBe(false);
        if (!result.ok) {
            expect(result.code).toBe("invalid_json");
        }
    });

    it("reports an invalid profile with field details", () => {
        const dir = makeTempDir();
        writeProfile(dir, JSON.stringify({ ...validProfile, schema: 2, extra: true }));
        const result = loadProductProfile({
            argv: ["--pop-product", dir],
            isPackaged: false,
            resourcesPath: "/unused",
        });
        expect(result.ok).toBe(false);
        if (!result.ok) {
            expect(result.code).toBe("invalid_profile");
            expect(result.message).toContain("extra");
            expect(result.message).toContain("schema");
        }
    });
});

describe("parsePopUserDataArg", () => {
    it("reads --pop-user-data=<dir>", () => {
        expect(parsePopUserDataArg(["app", "--pop-user-data=/tmp/profile-a", "--other"])).toBe("/tmp/profile-a");
    });

    it("reads --pop-user-data <dir>", () => {
        expect(parsePopUserDataArg(["app", "--pop-user-data", "/tmp/profile-b"])).toBe("/tmp/profile-b");
    });

    it("returns null when absent, empty or missing a value", () => {
        expect(parsePopUserDataArg(["app"])).toBeNull();
        expect(parsePopUserDataArg(["app", "--pop-user-data="])).toBeNull();
        expect(parsePopUserDataArg(["app", "--pop-user-data", "--flag"])).toBeNull();
    });
});

describe("parsePopServerDataArg", () => {
    it("reads --pop-server-data=<dir>", () => {
        expect(parsePopServerDataArg(["app", "--pop-server-data=/tmp/server-a", "--other"])).toBe("/tmp/server-a");
    });

    it("reads --pop-server-data <dir> next to --pop-user-data", () => {
        const argv = ["app", "--pop-user-data=/tmp/profile-a", "--pop-server-data", "/tmp/server-b"];
        expect(parsePopServerDataArg(argv)).toBe("/tmp/server-b");
        expect(parsePopUserDataArg(argv)).toBe("/tmp/profile-a");
    });

    it("does not match --pop-user-data as a server-data flag", () => {
        expect(parsePopServerDataArg(["app", "--pop-user-data=/tmp/profile-a"])).toBeNull();
    });

    it("returns null when absent, empty or missing a value", () => {
        expect(parsePopServerDataArg(["app"])).toBeNull();
        expect(parsePopServerDataArg(["app", "--pop-server-data="])).toBeNull();
        expect(parsePopServerDataArg(["app", "--pop-server-data", "--flag"])).toBeNull();
        expect(parsePopServerDataArg(["app", "--pop-server-data", "  "])).toBeNull();
    });
});
