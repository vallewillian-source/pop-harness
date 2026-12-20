import { join, posix, win32 } from "node:path";

export const SERVER_RESOURCE_DIR = "server";

export const SERVER_CONFIG_FILENAME = "poph.toml";

export const SERVER_STATE_FILENAME = "state.json";

export const SERVER_SECRETS_FILENAME = "secrets.bin";

export const SERVER_DATA_DIRNAME = "data";

export const SERVER_LOGS_DIRNAME = "logs";

export const SERVER_LOG_FILENAME = "poph.log";

export const POPH_BINARY_BASENAME = "poph";

export const POPH_EXTRACTOR_BASENAME = "poph-extractor";

export type ServerPlatform = NodeJS.Platform;

export type ServerDirOptions = {
    platform: ServerPlatform;
    homeDir: string;
    env: Readonly<Record<string, string | undefined>>;
    overrideDir?: string | null;
};

export type ServerPaths = {
    serverDir: string;
    dataDir: string;
    configPath: string;
    statePath: string;
    secretsPath: string;
    logsDir: string;
    logPath: string;
};

function pathApi(platform: ServerPlatform): typeof posix {
    return platform === "win32" ? win32 : posix;
}

function nonEmpty(value: string | undefined | null): string | null {
    if (typeof value !== "string") {
        return null;
    }
    const trimmed = value.trim();
    return trimmed === "" ? null : trimmed;
}

export function resolveServerDir(options: ServerDirOptions): string {
    const api = pathApi(options.platform);
    const override = nonEmpty(options.overrideDir ?? null);
    if (override !== null) {
        return api.resolve(override);
    }
    if (options.platform === "win32") {
        const localAppData = nonEmpty(options.env["LOCALAPPDATA"]);
        const base = localAppData ?? api.join(options.homeDir, "AppData", "Local");
        return api.join(base, "POP Harness", "server");
    }
    if (options.platform === "darwin") {
        return api.join(options.homeDir, "Library", "Application Support", "POP Harness", "server");
    }
    const xdgDataHome = nonEmpty(options.env["XDG_DATA_HOME"]);
    const base = xdgDataHome ?? api.join(options.homeDir, ".local", "share");
    return api.join(base, "pop-harness", "server");
}

export function serverBinaryName(platform: ServerPlatform): string {
    return platform === "win32" ? `${POPH_BINARY_BASENAME}.exe` : POPH_BINARY_BASENAME;
}

export function extractorBinaryName(platform: ServerPlatform): string {
    return platform === "win32" ? `${POPH_EXTRACTOR_BASENAME}.exe` : POPH_EXTRACTOR_BASENAME;
}

export function buildServerPaths(serverDir: string, platform: ServerPlatform): ServerPaths {
    const api = pathApi(platform);
    const logsDir = api.join(serverDir, SERVER_LOGS_DIRNAME);
    return {
        serverDir,
        dataDir: api.join(serverDir, SERVER_DATA_DIRNAME),
        configPath: api.join(serverDir, SERVER_CONFIG_FILENAME),
        statePath: api.join(serverDir, SERVER_STATE_FILENAME),
        secretsPath: api.join(serverDir, SERVER_SECRETS_FILENAME),
        logsDir,
        logPath: api.join(logsDir, SERVER_LOG_FILENAME),
    };
}

export function resolveServerPaths(options: ServerDirOptions): ServerPaths {
    return buildServerPaths(resolveServerDir(options), options.platform);
}
