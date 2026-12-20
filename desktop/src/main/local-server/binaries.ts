import { existsSync } from "node:fs";
import { posix, win32 } from "node:path";
import { SERVER_RESOURCE_DIR, extractorBinaryName, serverBinaryName } from "./paths.js";

export const DEV_BINARY_ENV = "POPH_BINARY";

export const DEV_BINARY_DIR_ENV = "POPH_SERVER_BIN_DIR";

export const DEV_EXTRACTOR_ENV = "POPH_EXTRACTOR_BINARY";

export type BinarySource = "packaged" | "dev";

export type ResolvedBinaries = {
    poph: string;
    extractor: string | null;
    source: BinarySource;
};

export type BinaryResolution =
    | { ok: true; binaries: ResolvedBinaries; missing: string[] }
    | { ok: false; code: "missing_binary"; message: string; missing: string[] };

export type ResolveBinariesInput = {
    platform?: NodeJS.Platform;
    isPackaged: boolean;
    resourcesPath?: string | null;
    env?: Readonly<Record<string, string | undefined>>;
    devBinaryDir?: string | null;
    exists?: (path: string) => boolean;
};

function pathApi(platform: NodeJS.Platform): typeof posix {
    return platform === "win32" ? win32 : posix;
}

function nonEmpty(value: string | null | undefined): string | null {
    if (typeof value !== "string") {
        return null;
    }
    const trimmed = value.trim();
    return trimmed === "" ? null : trimmed;
}

function missingResult(missing: string[]): BinaryResolution {
    return {
        ok: false,
        code: "missing_binary",
        message: `missing server binary: ${missing.join(", ")}`,
        missing,
    };
}

export function resolveServerBinaries(input: ResolveBinariesInput): BinaryResolution {
    const platform = input.platform ?? process.platform;
    const api = pathApi(platform);
    const exists = input.exists ?? existsSync;
    if (input.isPackaged) {
        const resourcesPath = nonEmpty(input.resourcesPath);
        if (resourcesPath === null) {
            return { ok: false, code: "missing_binary", message: "resources path is unavailable", missing: [] };
        }
        const base = api.join(resourcesPath, SERVER_RESOURCE_DIR);
        const poph = api.join(base, serverBinaryName(platform));
        const extractor = api.join(base, extractorBinaryName(platform));
        const missing: string[] = [];
        if (!exists(poph)) {
            missing.push(poph);
        }
        if (!exists(extractor)) {
            missing.push(extractor);
        }
        if (missing.length > 0) {
            return missingResult(missing);
        }
        return { ok: true, binaries: { poph, extractor, source: "packaged" }, missing: [] };
    }
    const env = input.env ?? {};
    const envBinary = nonEmpty(env[DEV_BINARY_ENV]);
    const envDir = nonEmpty(env[DEV_BINARY_DIR_ENV]);
    const inputDir = nonEmpty(input.devBinaryDir);
    let poph: string | null = null;
    if (envBinary !== null) {
        poph = envBinary;
    } else {
        const directory = envDir ?? inputDir;
        if (directory !== null) {
            poph = api.join(directory, serverBinaryName(platform));
        }
    }
    if (poph === null) {
        return {
            ok: false,
            code: "missing_binary",
            message: `server binary is not configured: set ${DEV_BINARY_ENV} or ${DEV_BINARY_DIR_ENV}`,
            missing: [],
        };
    }
    const missing: string[] = [];
    if (!exists(poph)) {
        missing.push(poph);
    }
    const envExtractor = nonEmpty(env[DEV_EXTRACTOR_ENV]);
    const extractor = envExtractor ?? api.join(api.dirname(poph), extractorBinaryName(platform));
    let resolvedExtractor: string | null = extractor;
    if (!exists(extractor)) {
        if (envExtractor !== null) {
            missing.push(extractor);
        }
        resolvedExtractor = null;
    }
    if (missing.length > 0) {
        return missingResult(missing);
    }
    return {
        ok: true,
        binaries: { poph, extractor: resolvedExtractor, source: "dev" },
        missing: [],
    };
}
