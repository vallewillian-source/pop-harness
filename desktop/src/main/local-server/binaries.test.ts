import { describe, expect, it } from "vitest";
import { DEV_BINARY_DIR_ENV, DEV_BINARY_ENV, DEV_EXTRACTOR_ENV, resolveServerBinaries } from "./binaries.js";

describe("resolveServerBinaries packaged", () => {
    it("resolves both binaries from resourcesPath/server on Linux", () => {
        const result = resolveServerBinaries({
            platform: "linux",
            isPackaged: true,
            resourcesPath: "/opt/pop-harness/resources",
            exists: () => true,
        });
        expect(result).toEqual({
            ok: true,
            binaries: {
                poph: "/opt/pop-harness/resources/server/poph",
                extractor: "/opt/pop-harness/resources/server/poph-extractor",
                source: "packaged",
            },
            missing: [],
        });
    });

    it("uses Windows names and separators on win32", () => {
        const result = resolveServerBinaries({
            platform: "win32",
            isPackaged: true,
            resourcesPath: "C:\\Program Files\\POP Harness\\resources",
            exists: () => true,
        });
        expect(result).toEqual({
            ok: true,
            binaries: {
                poph: "C:\\Program Files\\POP Harness\\resources\\server\\poph.exe",
                extractor: "C:\\Program Files\\POP Harness\\resources\\server\\poph-extractor.exe",
                source: "packaged",
            },
            missing: [],
        });
    });

    it("ignores the development overrides when packaged", () => {
        const probed: string[] = [];
        const result = resolveServerBinaries({
            platform: "linux",
            isPackaged: true,
            resourcesPath: "/opt/app/resources",
            env: {
                [DEV_BINARY_ENV]: "/tmp/dev/poph",
                [DEV_BINARY_DIR_ENV]: "/tmp/dev",
                [DEV_EXTRACTOR_ENV]: "/tmp/dev/poph-extractor",
            },
            devBinaryDir: "/tmp/other",
            exists: (path) => {
                probed.push(path);
                return true;
            },
        });
        expect(result.ok).toBe(true);
        if (result.ok) {
            expect(result.binaries.source).toBe("packaged");
            expect(result.binaries.poph).toBe("/opt/app/resources/server/poph");
        }
        expect(probed).toEqual([
            "/opt/app/resources/server/poph",
            "/opt/app/resources/server/poph-extractor",
        ]);
    });

    it("reports every missing packaged binary", () => {
        const result = resolveServerBinaries({
            platform: "linux",
            isPackaged: true,
            resourcesPath: "/opt/app/resources",
            exists: () => false,
        });
        expect(result).toEqual({
            ok: false,
            code: "missing_binary",
            message:
                "missing server binary: /opt/app/resources/server/poph, /opt/app/resources/server/poph-extractor",
            missing: ["/opt/app/resources/server/poph", "/opt/app/resources/server/poph-extractor"],
        });
    });

    it("fails when resourcesPath is missing", () => {
        const result = resolveServerBinaries({
            platform: "linux",
            isPackaged: true,
            resourcesPath: null,
            exists: () => true,
        });
        expect(result.ok).toBe(false);
        if (!result.ok) {
            expect(result.code).toBe("missing_binary");
        }
    });
});

describe("resolveServerBinaries unpacked", () => {
    it("uses POPH_BINARY and the sibling extractor", () => {
        const result = resolveServerBinaries({
            platform: "linux",
            isPackaged: false,
            resourcesPath: "/ignored",
            env: { [DEV_BINARY_ENV]: "/work/target/release/poph" },
            exists: () => true,
        });
        expect(result).toEqual({
            ok: true,
            binaries: {
                poph: "/work/target/release/poph",
                extractor: "/work/target/release/poph-extractor",
                source: "dev",
            },
            missing: [],
        });
    });

    it("uses POPH_EXTRACTOR_BINARY when set", () => {
        const result = resolveServerBinaries({
            platform: "linux",
            isPackaged: false,
            env: {
                [DEV_BINARY_ENV]: "/work/target/release/poph",
                [DEV_EXTRACTOR_ENV]: "/tools/poph-extractor",
            },
            exists: () => true,
        });
        expect(result.ok).toBe(true);
        if (result.ok) {
            expect(result.binaries.extractor).toBe("/tools/poph-extractor");
        }
    });

    it("uses POPH_SERVER_BIN_DIR when set", () => {
        const result = resolveServerBinaries({
            platform: "win32",
            isPackaged: false,
            env: { [DEV_BINARY_DIR_ENV]: "C:\\work\\target\\release" },
            exists: () => true,
        });
        expect(result).toEqual({
            ok: true,
            binaries: {
                poph: "C:\\work\\target\\release\\poph.exe",
                extractor: "C:\\work\\target\\release\\poph-extractor.exe",
                source: "dev",
            },
            missing: [],
        });
    });

    it("uses the devBinaryDir input when no environment override exists", () => {
        const result = resolveServerBinaries({
            platform: "linux",
            isPackaged: false,
            devBinaryDir: "/work/target/release",
            exists: () => true,
        });
        expect(result.ok).toBe(true);
        if (result.ok) {
            expect(result.binaries.poph).toBe("/work/target/release/poph");
        }
    });

    it("keeps a missing sibling extractor optional in unpacked runs", () => {
        const result = resolveServerBinaries({
            platform: "linux",
            isPackaged: false,
            env: { [DEV_BINARY_ENV]: "/work/target/release/poph" },
            exists: (path) => !path.endsWith("poph-extractor"),
        });
        expect(result).toEqual({
            ok: true,
            binaries: {
                poph: "/work/target/release/poph",
                extractor: null,
                source: "dev",
            },
            missing: [],
        });
    });

    it("fails when an explicit extractor override is missing", () => {
        const result = resolveServerBinaries({
            platform: "linux",
            isPackaged: false,
            env: {
                [DEV_BINARY_ENV]: "/work/target/release/poph",
                [DEV_EXTRACTOR_ENV]: "/tools/missing-extractor",
            },
            exists: (path) => path.endsWith("/poph"),
        });
        expect(result.ok).toBe(false);
        if (!result.ok) {
            expect(result.missing).toEqual(["/tools/missing-extractor"]);
        }
    });

    it("fails when the poph binary is missing", () => {
        const result = resolveServerBinaries({
            platform: "linux",
            isPackaged: false,
            env: { [DEV_BINARY_ENV]: "/work/target/release/poph" },
            exists: () => false,
        });
        expect(result.ok).toBe(false);
        if (!result.ok) {
            expect(result.missing).toEqual(["/work/target/release/poph"]);
        }
    });

    it("fails when no override is configured", () => {
        const result = resolveServerBinaries({
            platform: "linux",
            isPackaged: false,
            env: {},
            exists: () => true,
        });
        expect(result).toEqual({
            ok: false,
            code: "missing_binary",
            message: `server binary is not configured: set ${DEV_BINARY_ENV} or ${DEV_BINARY_DIR_ENV}`,
            missing: [],
        });
    });
});
