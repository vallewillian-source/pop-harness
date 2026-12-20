import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { validateProductProfile, type ProductProfile } from "../shared/product.js";

export type ProductPathErrorCode = "missing_product_dir" | "missing_product_arg" | "empty_product_dir";

export type ProductPathResult =
    | { ok: true; path: string; profileDir: string }
    | { ok: false; code: ProductPathErrorCode; message: string };

export type ProductLoadErrorCode =
    | ProductPathErrorCode
    | "unreadable"
    | "invalid_json"
    | "invalid_profile";

export type ProductLoadResult =
    | { ok: true; profile: ProductProfile; profileDir: string; sourcePath: string }
    | { ok: false; code: ProductLoadErrorCode; message: string };

export type ProductArguments = {
    isPackaged: boolean;
    resourcesPath: string;
};

export type ProductLoadOptions = ProductArguments & {
    argv: readonly string[];
    readFile?: (path: string, encoding: "utf8") => string;
};

function parseFlagValue(argv: readonly string[], flag: string): { present: boolean; value: string | null } {
    const prefix = `${flag}=`;
    for (let index = 0; index < argv.length; index += 1) {
        const token = argv[index];
        if (token === undefined) {
            continue;
        }
        if (token === flag) {
            const next = argv[index + 1];
            if (next === undefined || next.startsWith("--")) {
                return { present: true, value: null };
            }
            return { present: true, value: next };
        }
        if (token.startsWith(prefix)) {
            return { present: true, value: token.slice(prefix.length) };
        }
    }
    return { present: false, value: null };
}

export function resolveProductPath(argv: readonly string[], options: ProductArguments): ProductPathResult {
    if (options.isPackaged) {
        const path = join(options.resourcesPath, "product.json");
        return { ok: true, path, profileDir: options.resourcesPath };
    }
    const parsed = parseFlagValue(argv, "--pop-product");
    if (!parsed.present) {
        return {
            ok: false,
            code: "missing_product_arg",
            message: "The --pop-product <dir> argument is required when running from source.",
        };
    }
    if (parsed.value === null || parsed.value.trim() === "") {
        return {
            ok: false,
            code: "empty_product_dir",
            message: "The --pop-product argument needs a directory that contains product.json.",
        };
    }
    const profileDir = resolve(parsed.value);
    return { ok: true, path: join(profileDir, "product.json"), profileDir };
}

export function loadProductProfile(options: ProductLoadOptions): ProductLoadResult {
    const pathResult = resolveProductPath(options.argv, options);
    if (!pathResult.ok) {
        return pathResult;
    }
    const readFile = options.readFile ?? ((path: string, encoding: "utf8") => readFileSync(path, encoding));
    let raw: string;
    try {
        raw = readFile(pathResult.path, "utf8");
    } catch (error) {
        const reason = error instanceof Error ? error.message : "read failed";
        return {
            ok: false,
            code: "unreadable",
            message: `Could not read the product profile at ${pathResult.path}: ${reason}`,
        };
    }
    let parsed: unknown;
    try {
        parsed = JSON.parse(raw);
    } catch {
        return {
            ok: false,
            code: "invalid_json",
            message: `The product profile at ${pathResult.path} is not valid JSON.`,
        };
    }
    const validation = validateProductProfile(parsed);
    if (!validation.ok) {
        const details = validation.errors.map((error) => `${error.field}: ${error.message}`).join("; ");
        return {
            ok: false,
            code: "invalid_profile",
            message: `The product profile at ${pathResult.path} is invalid: ${details}`,
        };
    }
    return {
        ok: true,
        profile: validation.profile,
        profileDir: dirname(pathResult.path),
        sourcePath: pathResult.path,
    };
}

function parsePopDirArg(argv: readonly string[], flag: string): string | null {
    const parsed = parseFlagValue(argv, flag);
    if (!parsed.present || parsed.value === null) {
        return null;
    }
    const trimmed = parsed.value.trim();
    if (trimmed === "" || trimmed.includes("\0")) {
        return null;
    }
    return resolve(trimmed);
}

export function parsePopUserDataArg(argv: readonly string[]): string | null {
    return parsePopDirArg(argv, "--pop-user-data");
}

export function parsePopServerDataArg(argv: readonly string[]): string | null {
    return parsePopDirArg(argv, "--pop-server-data");
}
