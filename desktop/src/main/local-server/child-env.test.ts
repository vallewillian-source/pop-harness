import { describe, expect, it } from "vitest";
import { CIPHER_KEY_ENV, buildChildEnv } from "./child-env.js";

describe("buildChildEnv", () => {
    const cipherKey = "cipher-key-value";

    it("copies only the POSIX allowlist and never NODE_OPTIONS or Electron variables", () => {
        const env = buildChildEnv({
            platform: "linux",
            parentEnv: {
                PATH: "/usr/bin",
                HOME: "/home/user",
                TMPDIR: "/tmp/user",
                TMP: "/tmp",
                TEMP: "/tmp-a",
                LANG: "C.UTF-8",
                LC_ALL: "C.UTF-8",
                NODE_OPTIONS: "--require evil",
                ELECTRON_RUN_AS_NODE: "1",
                ELECTRON_NO_ATTACH_CONSOLE: "1",
                RANDOM_SECRET: "nope",
                USERPROFILE: "C:\\Users\\user",
                LOCALAPPDATA: "C:\\Users\\user\\AppData\\Local",
                APPDATA: "C:\\Users\\user\\AppData\\Roaming",
                EMPTY: "",
            },
            secrets: { cipherKey },
        });
        expect(env).toEqual({
            PATH: "/usr/bin",
            HOME: "/home/user",
            TMPDIR: "/tmp/user",
            TMP: "/tmp",
            TEMP: "/tmp-a",
            LANG: "C.UTF-8",
            LC_ALL: "C.UTF-8",
            [CIPHER_KEY_ENV]: cipherKey,
        });
    });

    it("uses the Windows allowlist on win32", () => {
        const env = buildChildEnv({
            platform: "win32",
            parentEnv: {
                PATH: "C:\\Windows\\System32",
                USERPROFILE: "C:\\Users\\user",
                HOME: "/home/user",
                LOCALAPPDATA: "C:\\Users\\user\\AppData\\Local",
                APPDATA: "C:\\Users\\user\\AppData\\Roaming",
                TEMP: "C:\\Temp",
                TMP: "C:\\Temp",
                SystemRoot: "C:\\Windows",
                windir: "C:\\Windows",
                PATHEXT: ".COM;.EXE",
                LANG: "en-US",
                NODE_OPTIONS: "--trace-warnings",
                ELECTRON_RUN_AS_NODE: "1",
            },
            secrets: { cipherKey },
        });
        expect(env).toEqual({
            PATH: "C:\\Windows\\System32",
            HOME: "/home/user",
            USERPROFILE: "C:\\Users\\user",
            LOCALAPPDATA: "C:\\Users\\user\\AppData\\Local",
            APPDATA: "C:\\Users\\user\\AppData\\Roaming",
            TEMP: "C:\\Temp",
            TMP: "C:\\Temp",
            LANG: "en-US",
            SystemRoot: "C:\\Windows",
            windir: "C:\\Windows",
            PATHEXT: ".COM;.EXE",
            [CIPHER_KEY_ENV]: cipherKey,
        });
        expect(env["NODE_OPTIONS"]).toBeUndefined();
        expect(env["ELECTRON_RUN_AS_NODE"]).toBeUndefined();
    });

    it("injects the LLM key under the default environment name", () => {
        const env = buildChildEnv({
            platform: "linux",
            parentEnv: { PATH: "/usr/bin" },
            secrets: { cipherKey, llmKey: { value: "sk-llm-key" } },
        });
        expect(env["POPH_DESKTOP_LLM_KEY"]).toBe("sk-llm-key");
        expect(env[CIPHER_KEY_ENV]).toBe(cipherKey);
    });

    it("injects the LLM key under the configured environment name", () => {
        const env = buildChildEnv({
            platform: "linux",
            parentEnv: {},
            secrets: { cipherKey, llmKey: { envName: "SMOKE_LLM_KEY", value: "sk-custom" } },
        });
        expect(env["SMOKE_LLM_KEY"]).toBe("sk-custom");
        expect(env["POPH_DESKTOP_LLM_KEY"]).toBeUndefined();
    });

    it("omits the LLM key when it is missing or empty", () => {
        const withoutKey = buildChildEnv({
            platform: "linux",
            parentEnv: {},
            secrets: { cipherKey, llmKey: { value: null } },
        });
        expect(withoutKey["POPH_DESKTOP_LLM_KEY"]).toBeUndefined();
        const emptyKey = buildChildEnv({
            platform: "linux",
            parentEnv: {},
            secrets: { cipherKey, llmKey: { envName: "CUSTOM_KEY", value: "" } },
        });
        expect(emptyKey["CUSTOM_KEY"]).toBeUndefined();
    });

    it("requires a cipher key", () => {
        expect(() =>
            buildChildEnv({ platform: "linux", parentEnv: {}, secrets: { cipherKey: "" } }),
        ).toThrow("cipher key is required");
    });

    it("rejects an invalid or conflicting LLM environment name", () => {
        expect(() =>
            buildChildEnv({
                platform: "linux",
                parentEnv: {},
                secrets: { cipherKey, llmKey: { envName: "bad name", value: "value" } },
            }),
        ).toThrow("invalid LLM key environment name");
        expect(() =>
            buildChildEnv({
                platform: "linux",
                parentEnv: {},
                secrets: { cipherKey, llmKey: { envName: "PATH", value: "value" } },
            }),
        ).toThrow("conflicts with the child environment");
        expect(() =>
            buildChildEnv({
                platform: "linux",
                parentEnv: {},
                secrets: { cipherKey, llmKey: { envName: CIPHER_KEY_ENV, value: "value" } },
            }),
        ).toThrow("conflicts with the child environment");
    });

    it("does not mutate the parent environment", () => {
        const parentEnv = { PATH: "/usr/bin", NODE_OPTIONS: "--evil" };
        const env = buildChildEnv({ platform: "linux", parentEnv, secrets: { cipherKey } });
        env["PATH"] = "/changed";
        expect(parentEnv).toEqual({ PATH: "/usr/bin", NODE_OPTIONS: "--evil" });
    });
});
