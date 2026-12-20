import { describe, expect, it } from "vitest";
import {
    SERVER_RESOURCE_DIR,
    buildServerPaths,
    extractorBinaryName,
    resolveServerDir,
    resolveServerPaths,
    serverBinaryName,
} from "./paths.js";

describe("resolveServerDir", () => {
    it("uses XDG_DATA_HOME on Linux", () => {
        expect(
            resolveServerDir({
                platform: "linux",
                homeDir: "/home/user",
                env: { XDG_DATA_HOME: "/home/user/.local/share" },
            }),
        ).toBe("/home/user/.local/share/pop-harness/server");
    });

    it("falls back to ~/.local/share on Linux without XDG_DATA_HOME", () => {
        expect(resolveServerDir({ platform: "linux", homeDir: "/home/user", env: {} })).toBe(
            "/home/user/.local/share/pop-harness/server",
        );
    });

    it("ignores a blank XDG_DATA_HOME on Linux", () => {
        expect(resolveServerDir({ platform: "linux", homeDir: "/home/user", env: { XDG_DATA_HOME: "  " } })).toBe(
            "/home/user/.local/share/pop-harness/server",
        );
    });

    it("uses Application Support on macOS", () => {
        expect(resolveServerDir({ platform: "darwin", homeDir: "/Users/user", env: {} })).toBe(
            "/Users/user/Library/Application Support/POP Harness/server",
        );
    });

    it("uses LOCALAPPDATA on Windows", () => {
        expect(
            resolveServerDir({
                platform: "win32",
                homeDir: "C:\\Users\\user",
                env: { LOCALAPPDATA: "C:\\Users\\user\\AppData\\Local" },
            }),
        ).toBe("C:\\Users\\user\\AppData\\Local\\POP Harness\\server");
    });

    it("falls back to AppData\\\\Local on Windows without LOCALAPPDATA", () => {
        expect(resolveServerDir({ platform: "win32", homeDir: "C:\\Users\\user", env: {} })).toBe(
            "C:\\Users\\user\\AppData\\Local\\POP Harness\\server",
        );
    });

    it("honours the override dir on every platform", () => {
        expect(
            resolveServerDir({ platform: "linux", homeDir: "/home/user", env: {}, overrideDir: "/tmp/srv" }),
        ).toBe("/tmp/srv");
        expect(
            resolveServerDir({
                platform: "win32",
                homeDir: "C:\\Users\\user",
                env: {},
                overrideDir: "D:\\srv",
            }),
        ).toBe("D:\\srv");
    });

    it("ignores a blank override dir", () => {
        expect(
            resolveServerDir({ platform: "linux", homeDir: "/home/user", env: {}, overrideDir: " " }),
        ).toBe("/home/user/.local/share/pop-harness/server");
    });
});

describe("binary names", () => {
    it("adds .exe on Windows only", () => {
        expect(serverBinaryName("win32")).toBe("poph.exe");
        expect(extractorBinaryName("win32")).toBe("poph-extractor.exe");
        expect(serverBinaryName("linux")).toBe("poph");
        expect(serverBinaryName("darwin")).toBe("poph");
        expect(extractorBinaryName("linux")).toBe("poph-extractor");
    });

    it("exposes the server resource dir", () => {
        expect(SERVER_RESOURCE_DIR).toBe("server");
    });
});

describe("buildServerPaths", () => {
    it("builds POSIX paths under the server dir", () => {
        expect(buildServerPaths("/srv", "linux")).toEqual({
            serverDir: "/srv",
            dataDir: "/srv/data",
            configPath: "/srv/poph.toml",
            statePath: "/srv/state.json",
            secretsPath: "/srv/secrets.bin",
            logsDir: "/srv/logs",
            logPath: "/srv/logs/poph.log",
        });
    });

    it("builds Windows paths with backslashes", () => {
        expect(buildServerPaths("C:\\srv", "win32")).toEqual({
            serverDir: "C:\\srv",
            dataDir: "C:\\srv\\data",
            configPath: "C:\\srv\\poph.toml",
            statePath: "C:\\srv\\state.json",
            secretsPath: "C:\\srv\\secrets.bin",
            logsDir: "C:\\srv\\logs",
            logPath: "C:\\srv\\logs\\poph.log",
        });
    });

    it("resolves the full set from platform options", () => {
        const paths = resolveServerPaths({ platform: "darwin", homeDir: "/Users/user", env: {} });
        expect(paths.serverDir).toBe("/Users/user/Library/Application Support/POP Harness/server");
        expect(paths.configPath).toBe("/Users/user/Library/Application Support/POP Harness/server/poph.toml");
        expect(paths.logPath).toBe("/Users/user/Library/Application Support/POP Harness/server/logs/poph.log");
    });
});
