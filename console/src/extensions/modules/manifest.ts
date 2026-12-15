import {
    MODULE_ABI,
    ModuleError,
    type LoadedModule,
    type ModuleManifest,
} from "./contract";

const MANIFEST_TIMEOUT_MS = 3000;
const BUILD_ID_PATTERN = /^[A-Za-z0-9._-]{1,128}$/;
const ASSET_FILE_PATTERN = /^[A-Za-z0-9][A-Za-z0-9._-]{0,127}\.js$/;

export type FetchFn = (input: string, init?: RequestInit) => Promise<Response>;

export function defaultFetch(input: string, init?: RequestInit): Promise<Response> {
    return fetch(input, init);
}

export function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function nonEmptyString(value: unknown): string | null {
    return typeof value === "string" && value.trim() !== "" ? value.trim() : null;
}

export async function fetchBounded(
    input: string,
    init: RequestInit,
    timeoutMs: number,
    fetcher: FetchFn = defaultFetch,
): Promise<Response> {
    const controller = new AbortController();
    const parent = init.signal;
    const abort = () => controller.abort();
    if (parent !== null && parent !== undefined) {
        if (parent.aborted) controller.abort();
        else parent.addEventListener("abort", abort, { once: true });
    }
    const timer = setTimeout(() => controller.abort(), timeoutMs);
    try {
        return await fetcher(input, { ...init, signal: controller.signal });
    } finally {
        clearTimeout(timer);
        parent?.removeEventListener("abort", abort);
    }
}

export function mediaType(response: Response): string {
    return (response.headers.get("content-type") ?? "").split(";")[0]?.trim().toLowerCase() ?? "";
}

export function isJson(response: Response): boolean {
    return mediaType(response) === "application/json";
}

export function isJavaScript(response: Response): boolean {
    const type = mediaType(response);
    return (
        type === "text/javascript" ||
        type === "application/javascript" ||
        type === "application/x-javascript"
    );
}

export async function readJson(response: Response): Promise<unknown> {
    if (!isJson(response)) throw new ModuleError("wrong_mime");
    const text = await response.text();
    try {
        return JSON.parse(text) as unknown;
    } catch {
        throw new ModuleError("invalid_json");
    }
}

export function safeDecode(value: string): string {
    try {
        return decodeURIComponent(value);
    } catch {
        throw new ModuleError("invalid_path");
    }
}

export function parseModuleManifest(
    value: unknown,
    assetsPrefix: string,
    origin: string,
): ModuleManifest {
    if (!isRecord(value)) throw new ModuleError("invalid_manifest");
    const abi = value["abi"];
    const entry = value["entry"];
    const buildId = value["build_id"];
    if (typeof abi !== "number" || !Number.isInteger(abi) || abi !== MODULE_ABI) {
        throw new ModuleError("incompatible_abi");
    }
    if (typeof entry !== "string" || entry === "" || entry.length > 2048) {
        throw new ModuleError("invalid_entry");
    }
    if (typeof buildId !== "string" || !BUILD_ID_PATTERN.test(buildId)) {
        throw new ModuleError("invalid_build");
    }
    let url: URL;
    try {
        url = new URL(entry, origin);
    } catch {
        throw new ModuleError("invalid_entry");
    }
    if (url.origin !== origin || url.search !== "" || url.hash !== "") {
        throw new ModuleError("invalid_entry");
    }
    const assetPrefix = `${assetsPrefix}assets/`;
    if (!url.pathname.startsWith(assetPrefix)) {
        throw new ModuleError("invalid_entry");
    }
    const file = safeDecode(url.pathname.slice(assetPrefix.length));
    if (!ASSET_FILE_PATTERN.test(file)) throw new ModuleError("invalid_entry");
    return { abi, entry: url.pathname, build_id: buildId };
}

export async function loadModuleManifest(
    assetsPrefix: string,
    options: { signal?: AbortSignal; fetcher?: FetchFn; timeoutMs?: number } = {},
): Promise<ModuleManifest> {
    const response = await fetchBounded(
        `${assetsPrefix}manifest.json`,
        {
            method: "GET",
            headers: { accept: "application/json" },
            cache: "no-store",
            credentials: "same-origin",
            signal: options.signal,
        },
        options.timeoutMs ?? MANIFEST_TIMEOUT_MS,
        options.fetcher,
    );
    if (!response.ok) throw new ModuleError("manifest_unavailable", response.status);
    return parseModuleManifest(await readJson(response), assetsPrefix, window.location.origin);
}

async function defaultImportModule(entry: string): Promise<unknown> {
    return import(/* @vite-ignore */ entry) as Promise<unknown>;
}

export async function loadExternalModule(
    entry: string,
    assetsPrefix: string,
    options: {
        importer?: (entry: string) => Promise<unknown>;
        signal?: AbortSignal;
        fetcher?: FetchFn;
    } = {},
): Promise<LoadedModule> {
    const manifest = parseModuleManifest(
        { abi: MODULE_ABI, entry, build_id: "runtime" },
        assetsPrefix,
        window.location.origin,
    );
    const response = await fetchBounded(
        manifest.entry,
        {
            method: "GET",
            headers: { accept: "text/javascript" },
            cache: "force-cache",
            credentials: "same-origin",
            signal: options.signal,
        },
        MANIFEST_TIMEOUT_MS,
        options.fetcher,
    );
    if (!response.ok) throw new ModuleError("asset_unavailable", response.status);
    if (!isJavaScript(response)) throw new ModuleError("wrong_mime");
    const importer = options.importer ?? defaultImportModule;
    const loaded: unknown = await importer(manifest.entry);
    if (!isRecord(loaded)) throw new ModuleError("invalid_module");
    const declaredAbi = loaded["MODULE_ABI"];
    if (
        typeof declaredAbi === "number" &&
        Number.isInteger(declaredAbi) &&
        declaredAbi !== MODULE_ABI
    ) {
        throw new ModuleError("incompatible_abi");
    }
    const mount = loaded["mount"] ?? loaded["default"];
    if (typeof mount !== "function") throw new ModuleError("invalid_module");
    return { mount: mount as LoadedModule["mount"] };
}
