import { readFileSync, realpathSync, statSync } from "node:fs";
import { extname, isAbsolute, join, relative, resolve, sep } from "node:path";
import {
    APP_CONTENT_SECURITY_POLICY,
    APP_HOST,
    APP_ORIGIN,
    APP_SCHEME,
} from "./constants.js";

export const APP_RESPONSE_HEADERS: Record<string, string> = {
    "Content-Security-Policy": APP_CONTENT_SECURITY_POLICY,
    "X-Content-Type-Options": "nosniff",
    "Referrer-Policy": "no-referrer",
    "Cache-Control": "no-store",
};

const CONTENT_TYPES: Record<string, string> = {
    ".html": "text/html; charset=utf-8",
    ".htm": "text/html; charset=utf-8",
    ".js": "text/javascript; charset=utf-8",
    ".mjs": "text/javascript; charset=utf-8",
    ".css": "text/css; charset=utf-8",
    ".json": "application/json; charset=utf-8",
    ".map": "application/json; charset=utf-8",
    ".svg": "image/svg+xml",
    ".png": "image/png",
    ".jpg": "image/jpeg",
    ".jpeg": "image/jpeg",
    ".webp": "image/webp",
    ".gif": "image/gif",
    ".ico": "image/x-icon",
    ".woff": "font/woff",
    ".woff2": "font/woff2",
    ".ttf": "font/ttf",
    ".otf": "font/otf",
};

export type ResolvedAppAsset =
    | { ok: true; filePath: string; contentType: string }
    | { ok: false; status: number };

function contentTypeFor(filePath: string): string {
    const ext = extname(filePath).toLowerCase();
    return CONTENT_TYPES[ext] ?? "application/octet-stream";
}

function decodeSegment(segment: string): string | null {
    let decoded: string;
    try {
        decoded = decodeURIComponent(segment);
    } catch {
        return null;
    }
    if (decoded.length === 0) {
        return null;
    }
    if (decoded === "." || decoded === "..") {
        return null;
    }
    if (decoded.includes("/") || decoded.includes("\\") || decoded.includes("\0") || decoded.includes(":")) {
        return null;
    }
    return decoded;
}

export type PathFlavor = {
    relative(from: string, to: string): string;
    sep: string;
    isAbsolute(path: string): boolean;
};

const defaultPathFlavor: PathFlavor = { relative, sep, isAbsolute };

export function isInsideRoot(
    root: string,
    candidate: string,
    pathFlavor: PathFlavor = defaultPathFlavor,
): boolean {
    const rel = pathFlavor.relative(root, candidate);
    if (rel === "" || rel === ".") {
        return false;
    }
    if (pathFlavor.isAbsolute(rel)) {
        return false;
    }
    if (/^[A-Za-z]:/.test(rel)) {
        return false;
    }
    const parts = rel.split(pathFlavor.sep);
    if (parts.some((part) => part === "" || part === "." || part === "..")) {
        return false;
    }
    return true;
}

export function resolveAppAsset(requestUrl: string, rendererRoot: string): ResolvedAppAsset {
    let parsed: URL;
    try {
        parsed = new URL(requestUrl);
    } catch {
        return { ok: false, status: 400 };
    }
    if (parsed.protocol !== `${APP_SCHEME}:` || parsed.host !== APP_HOST) {
        return { ok: false, status: 404 };
    }
    if (parsed.username !== "" || parsed.password !== "") {
        return { ok: false, status: 404 };
    }
    if (`${parsed.protocol}//${parsed.host}` !== APP_ORIGIN) {
        return { ok: false, status: 404 };
    }
    const rawPath = parsed.pathname;
    if (!rawPath.startsWith("/")) {
        return { ok: false, status: 404 };
    }
    if (rawPath.includes("\\") || rawPath.includes("\0")) {
        return { ok: false, status: 404 };
    }
    const rawSegments = rawPath.slice(1).split("/");
    const segments: string[] = [];
    for (const rawSegment of rawSegments) {
        if (rawSegment === "") {
            continue;
        }
        if (rawSegment.includes("\\") || rawSegment.includes("\0")) {
            return { ok: false, status: 404 };
        }
        const decoded = decodeSegment(rawSegment);
        if (decoded === null) {
            return { ok: false, status: 400 };
        }
        segments.push(decoded);
    }
    if (segments.length === 0) {
        return { ok: false, status: 404 };
    }
    const root = resolve(rendererRoot);
    const candidate = resolve(root, ...segments);
    if (!isInsideRoot(root, candidate)) {
        return { ok: false, status: 404 };
    }
    let realRoot: string;
    let realCandidate: string;
    try {
        realRoot = realpathSync(root);
        realCandidate = realpathSync(candidate);
    } catch {
        return { ok: false, status: 404 };
    }
    if (!isInsideRoot(realRoot, realCandidate)) {
        return { ok: false, status: 404 };
    }
    let stats;
    try {
        stats = statSync(realCandidate);
    } catch {
        return { ok: false, status: 404 };
    }
    if (!stats.isFile()) {
        return { ok: false, status: 404 };
    }
    return { ok: true, filePath: realCandidate, contentType: contentTypeFor(realCandidate) };
}

function responseWithHeaders(status: number, headers: Record<string, string>, body: Uint8Array | null): Response {
    return new Response(body as unknown as ConstructorParameters<typeof Response>[0], {
        status,
        headers: { ...APP_RESPONSE_HEADERS, ...headers },
    });
}

export type AppProtocolHandler = (request: Request) => Promise<Response>;

export function createAppProtocolHandler(
    rendererRoot: string,
    readFile: (filePath: string) => Buffer = readFileSync,
): AppProtocolHandler {
    return async (request: Request): Promise<Response> => {
        const method = request.method.toUpperCase();
        if (method !== "GET" && method !== "HEAD") {
            return responseWithHeaders(405, { "Content-Type": "text/plain; charset=utf-8", Allow: "GET, HEAD" }, null);
        }
        const resolved = resolveAppAsset(request.url, rendererRoot);
        if (!resolved.ok) {
            return responseWithHeaders(resolved.status, { "Content-Type": "text/plain; charset=utf-8" }, null);
        }
        let data: Buffer;
        try {
            data = readFile(resolved.filePath);
        } catch {
            return responseWithHeaders(404, { "Content-Type": "text/plain; charset=utf-8" }, null);
        }
        const headers = {
            "Content-Type": resolved.contentType,
            "Content-Length": String(data.length),
        };
        if (method === "HEAD") {
            return responseWithHeaders(200, headers, null);
        }
        return responseWithHeaders(200, headers, new Uint8Array(data));
    };
}

export function isAppOrigin(value: string): boolean {
    try {
        const parsed = new URL(value);
        return `${parsed.protocol}//${parsed.host}` === APP_ORIGIN && parsed.username === "" && parsed.password === "";
    } catch {
        return false;
    }
}

export function joinRendererRoot(baseDir: string): string {
    return join(baseDir, "out", "renderer");
}
