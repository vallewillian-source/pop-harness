import { DEFAULT_LLM_KEY_ENV } from "./types.js";

export const CHILD_ENV_POSIX_ALLOWLIST: readonly string[] = [
    "PATH",
    "HOME",
    "TMPDIR",
    "TMP",
    "TEMP",
    "LANG",
    "LC_ALL",
];

export const CHILD_ENV_WINDOWS_ALLOWLIST: readonly string[] = [
    "PATH",
    "HOME",
    "USERPROFILE",
    "LOCALAPPDATA",
    "APPDATA",
    "TEMP",
    "TMP",
    "LANG",
    "LC_ALL",
    "SystemRoot",
    "windir",
    "PATHEXT",
];

export const CIPHER_KEY_ENV = "POPH_CIPHER_KEY";

const ENVIRONMENT_NAME_PATTERN = /^[A-Za-z_][A-Za-z0-9_]*$/;

export type ChildEnvSecretInput = {
    cipherKey: string;
    llmKey?: {
        envName?: string | null;
        value?: string | null;
    } | null;
};

export type BuildChildEnvInput = {
    parentEnv: Readonly<Record<string, string | undefined>>;
    platform?: NodeJS.Platform;
    secrets: ChildEnvSecretInput;
};

export function allowedChildEnvNames(platform: NodeJS.Platform): readonly string[] {
    return platform === "win32" ? CHILD_ENV_WINDOWS_ALLOWLIST : CHILD_ENV_POSIX_ALLOWLIST;
}

export function buildChildEnv(input: BuildChildEnvInput): Record<string, string> {
    const platform = input.platform ?? process.platform;
    const allowlist = allowedChildEnvNames(platform);
    const env: Record<string, string> = {};
    for (const name of allowlist) {
        const value = input.parentEnv[name];
        if (typeof value === "string" && value !== "") {
            env[name] = value;
        }
    }
    const cipherKey = input.secrets.cipherKey;
    if (typeof cipherKey !== "string" || cipherKey === "") {
        throw new Error("cipher key is required for the child environment");
    }
    env[CIPHER_KEY_ENV] = cipherKey;
    const llmKey = input.secrets.llmKey ?? null;
    if (llmKey !== null) {
        const rawName = llmKey.envName;
        const envName = typeof rawName === "string" && rawName.trim() !== "" ? rawName.trim() : DEFAULT_LLM_KEY_ENV;
        if (!ENVIRONMENT_NAME_PATTERN.test(envName)) {
            throw new Error("invalid LLM key environment name");
        }
        if (allowlist.includes(envName) || envName === CIPHER_KEY_ENV) {
            throw new Error("LLM key environment name conflicts with the child environment");
        }
        if (typeof llmKey.value === "string" && llmKey.value !== "") {
            env[envName] = llmKey.value;
        }
    }
    return env;
}
