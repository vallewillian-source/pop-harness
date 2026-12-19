export type ServerInputWarning = "insecure_http";

export type ServerInputErrorCode =
    | "empty"
    | "invalid_input"
    | "invalid_scheme"
    | "invalid_url"
    | "invalid_host"
    | "invalid_port"
    | "credentials_not_allowed"
    | "path_not_allowed"
    | "query_not_allowed"
    | "fragment_not_allowed";

export type NormalizeServerInputResult =
    | { ok: true; origin: string; warning?: ServerInputWarning }
    | { ok: false; code: ServerInputErrorCode };

const SCHEME_PATTERN = /^([A-Za-z][A-Za-z0-9+.-]*):\/\//;

const DOMAIN_LABEL_PATTERN = /^[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?$/;

const IPV4_OCTET_PATTERN = /^(?:0|[1-9]\d{0,2})$/;

const NUMERIC_HOST_PATTERN = /^[0-9.]+$/;

const DIGITS_PATTERN = /^\d+$/;

function isValidIpv4(host: string): boolean {
    const parts = host.split(".");
    if (parts.length !== 4) {
        return false;
    }
    for (const part of parts) {
        if (!IPV4_OCTET_PATTERN.test(part)) {
            return false;
        }
        if (Number(part) > 255) {
            return false;
        }
    }
    return true;
}

function isValidHostname(host: string): boolean {
    if (host.length === 0 || host.length > 253) {
        return false;
    }
    if (NUMERIC_HOST_PATTERN.test(host)) {
        return isValidIpv4(host);
    }
    const labels = host.split(".");
    return labels.every((label) => label.length >= 1 && label.length <= 63 && DOMAIN_LABEL_PATTERN.test(label));
}

function normalizePort(value: string): string | null {
    if (!DIGITS_PATTERN.test(value)) {
        return null;
    }
    const port = Number(value);
    if (!Number.isInteger(port) || port < 1 || port > 65535) {
        return null;
    }
    return String(port);
}

function splitTail(remainder: string): { ok: true; authority: string } | { ok: false; code: ServerInputErrorCode } {
    let index = -1;
    for (let position = 0; position < remainder.length; position += 1) {
        const character = remainder[position];
        if (character === "/" || character === "?" || character === "#") {
            index = position;
            break;
        }
    }
    if (index === -1) {
        return { ok: true, authority: remainder };
    }
    const authority = remainder.slice(0, index);
    const tail = remainder.slice(index);
    if (tail.startsWith("?")) {
        return { ok: false, code: "query_not_allowed" };
    }
    if (tail.startsWith("#")) {
        return { ok: false, code: "fragment_not_allowed" };
    }
    const queryIndex = tail.indexOf("?");
    const fragmentIndex = tail.indexOf("#");
    let pathEnd = tail.length;
    if (queryIndex !== -1 && queryIndex < pathEnd) {
        pathEnd = queryIndex;
    }
    if (fragmentIndex !== -1 && fragmentIndex < pathEnd) {
        pathEnd = fragmentIndex;
    }
    if (tail.slice(0, pathEnd) !== "/") {
        return { ok: false, code: "path_not_allowed" };
    }
    if (queryIndex !== -1) {
        return { ok: false, code: "query_not_allowed" };
    }
    if (fragmentIndex !== -1) {
        return { ok: false, code: "fragment_not_allowed" };
    }
    return { ok: true, authority };
}

type AuthorityResult =
    | { ok: true; host: string; authority: string }
    | { ok: false; code: ServerInputErrorCode };

function parseAuthority(authority: string): AuthorityResult {
    if (authority.length === 0) {
        return { ok: false, code: "invalid_host" };
    }
    if (authority.includes("@")) {
        return { ok: false, code: "credentials_not_allowed" };
    }
    let host = "";
    let port: string | null = null;
    if (authority.startsWith("[")) {
        const close = authority.indexOf("]");
        if (close === -1) {
            return { ok: false, code: "invalid_host" };
        }
        const inside = authority.slice(1, close);
        if (inside.length === 0) {
            return { ok: false, code: "invalid_host" };
        }
        const after = authority.slice(close + 1);
        if (after.length > 0) {
            if (!after.startsWith(":")) {
                return { ok: false, code: "invalid_host" };
            }
            port = after.slice(1);
        }
        let probe: URL;
        try {
            probe = new URL(`http://[${inside}]`);
        } catch {
            return { ok: false, code: "invalid_host" };
        }
        if (probe.hostname === "") {
            return { ok: false, code: "invalid_host" };
        }
        host = probe.hostname.toLowerCase();
    } else {
        if (authority.includes("[") || authority.includes("]")) {
            return { ok: false, code: "invalid_host" };
        }
        const colon = authority.indexOf(":");
        let hostPart = authority;
        if (colon !== -1) {
            if (authority.indexOf(":", colon + 1) !== -1) {
                return { ok: false, code: "invalid_host" };
            }
            hostPart = authority.slice(0, colon);
            port = authority.slice(colon + 1);
        }
        if (hostPart.length === 0 || !isValidHostname(hostPart)) {
            return { ok: false, code: "invalid_host" };
        }
        host = hostPart.toLowerCase();
    }
    if (port !== null) {
        const normalizedPort = normalizePort(port);
        if (normalizedPort === null) {
            return { ok: false, code: "invalid_port" };
        }
        return { ok: true, host, authority: `${host}:${normalizedPort}` };
    }
    return { ok: true, host, authority: host };
}

function isLoopbackHost(host: string): boolean {
    if (host === "localhost" || host === "[::1]") {
        return true;
    }
    if (isValidIpv4(host)) {
        const first = Number(host.split(".")[0]);
        return first === 127;
    }
    return false;
}

function isPrivateHost(host: string): boolean {
    if (isValidIpv4(host)) {
        const octets = host.split(".").map((octet) => Number(octet));
        const first = octets[0];
        const second = octets[1];
        if (first === 10) {
            return true;
        }
        if (first === 172 && second !== undefined && second >= 16 && second <= 31) {
            return true;
        }
        if (first === 192 && second === 168) {
            return true;
        }
        if (first === 169 && second === 254) {
            return true;
        }
        if (first === 100 && second !== undefined && second >= 64 && second <= 127) {
            return true;
        }
        return false;
    }
    if (host.startsWith("[") && host.endsWith("]")) {
        const inside = host.slice(1, -1).toLowerCase();
        const firstHextet = inside.split(":").find((part) => part.length > 0);
        if (firstHextet === undefined) {
            return false;
        }
        const value = Number.parseInt(firstHextet, 16);
        if (!Number.isFinite(value)) {
            return false;
        }
        if ((value & 0xfe00) === 0xfc00) {
            return true;
        }
        if ((value & 0xffc0) === 0xfe80) {
            return true;
        }
        return false;
    }
    return false;
}

function defaultSchemeFor(host: string): "http" | "https" {
    if (isLoopbackHost(host) || isPrivateHost(host)) {
        return "http";
    }
    return "https";
}

export function normalizeServerInput(input: string): NormalizeServerInputResult {
    if (typeof input !== "string") {
        return { ok: false, code: "invalid_input" };
    }
    const raw = input.trim();
    if (raw.length === 0) {
        return { ok: false, code: "empty" };
    }
    if (/\s/.test(raw)) {
        return { ok: false, code: "invalid_input" };
    }
    let explicitScheme: "http" | "https" | null = null;
    let remainder = raw;
    const schemeMatch = SCHEME_PATTERN.exec(raw);
    if (schemeMatch !== null) {
        const candidate = schemeMatch[1]!.toLowerCase();
        if (candidate !== "http" && candidate !== "https") {
            return { ok: false, code: "invalid_scheme" };
        }
        explicitScheme = candidate;
        remainder = raw.slice(schemeMatch[0].length);
    }
    const split = splitTail(remainder);
    if (!split.ok) {
        return split;
    }
    const parsed = parseAuthority(split.authority);
    if (!parsed.ok) {
        return parsed;
    }
    const scheme = explicitScheme ?? defaultSchemeFor(parsed.host);
    let url: URL;
    try {
        url = new URL(`${scheme}://${parsed.authority}`);
    } catch {
        return { ok: false, code: "invalid_url" };
    }
    if (url.hostname === "" || url.origin === "null") {
        return { ok: false, code: "invalid_host" };
    }
    if (scheme === "http" && !isLoopbackHost(parsed.host)) {
        return { ok: true, origin: url.origin, warning: "insecure_http" };
    }
    return { ok: true, origin: url.origin };
}
