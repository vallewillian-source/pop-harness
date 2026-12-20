export const PRODUCT_PROFILE_SCHEMA = 1;

export type PromptServerConfig = { mode: "prompt"; local?: boolean };

export type FixedServerConfig = { mode: "fixed"; url: string };

export type ProductServerConfig = PromptServerConfig | FixedServerConfig;

export type ProductProfile = {
    schema: 1;
    id: string;
    appId: string;
    productName: string;
    executableName: string;
    description: string;
    linuxCategory: string;
    server: ProductServerConfig;
};

export type ProductProfileErrorCode =
    | "not_object"
    | "unknown_key"
    | "missing_key"
    | "invalid_schema"
    | "invalid_id"
    | "invalid_app_id"
    | "invalid_product_name"
    | "invalid_executable_name"
    | "invalid_description"
    | "invalid_linux_category"
    | "invalid_server"
    | "invalid_server_mode"
    | "unknown_server_key"
    | "missing_server_url"
    | "invalid_server_url"
    | "invalid_server_local";

export type ProductProfileError = {
    code: ProductProfileErrorCode;
    field: string;
    message: string;
};

export type ProductProfileValidation =
    | { ok: true; profile: ProductProfile }
    | { ok: false; errors: ProductProfileError[] };

const ROOT_KEYS = [
    "schema",
    "id",
    "appId",
    "productName",
    "executableName",
    "description",
    "linuxCategory",
    "server",
] as const;

const ROOT_KEY_SET = new Set<string>(ROOT_KEYS);

const ID_PATTERN = /^[a-z0-9]+(-[a-z0-9]+)*$/;

const APP_ID_PATTERN = /^[A-Za-z](?:[A-Za-z0-9-]*[A-Za-z0-9])?(?:\.[A-Za-z](?:[A-Za-z0-9-]*[A-Za-z0-9])?)+$/;

const EXECUTABLE_NAME_PATTERN = /^[a-z0-9-]+$/;

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

function hasKey(record: Record<string, unknown>, key: string): boolean {
    return Object.prototype.hasOwnProperty.call(record, key);
}

export function isHttpOrigin(value: string): boolean {
    if (typeof value !== "string") {
        return false;
    }
    if (value.length === 0 || value !== value.trim()) {
        return false;
    }
    if (value.includes("?") || value.includes("#")) {
        return false;
    }
    let parsed: URL;
    try {
        parsed = new URL(value);
    } catch {
        return false;
    }
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
        return false;
    }
    if (parsed.username !== "" || parsed.password !== "") {
        return false;
    }
    if (parsed.hostname === "") {
        return false;
    }
    return value === parsed.origin;
}

function validateServer(value: unknown, errors: ProductProfileError[]): void {
    if (!isRecord(value)) {
        errors.push({ code: "invalid_server", field: "server", message: "server must be an object" });
        return;
    }
    const mode = value["mode"];
    if (mode !== "prompt" && mode !== "fixed") {
        errors.push({
            code: "invalid_server_mode",
            field: "server.mode",
            message: 'server.mode must be "prompt" or "fixed"',
        });
        for (const key of Object.keys(value).sort()) {
            if (key !== "mode") {
                errors.push({ code: "unknown_server_key", field: `server.${key}`, message: `unknown server key: ${key}` });
            }
        }
        return;
    }
    const allowed = mode === "prompt" ? new Set(["mode", "local"]) : new Set(["mode", "url"]);
    for (const key of Object.keys(value).sort()) {
        if (!allowed.has(key)) {
            errors.push({ code: "unknown_server_key", field: `server.${key}`, message: `unknown server key: ${key}` });
        }
    }
    if (mode === "prompt" && hasKey(value, "local") && typeof value["local"] !== "boolean") {
        errors.push({
            code: "invalid_server_local",
            field: "server.local",
            message: "server.local must be a boolean",
        });
    }
    if (mode === "fixed") {
        if (!hasKey(value, "url") || value["url"] === undefined) {
            errors.push({ code: "missing_server_url", field: "server.url", message: "fixed server requires a url" });
            return;
        }
        const url = value["url"];
        if (typeof url !== "string" || !isHttpOrigin(url)) {
            errors.push({
                code: "invalid_server_url",
                field: "server.url",
                message: "server.url must be an http(s) origin without path, query, fragment or credentials",
            });
        }
    }
}

export function validateProductProfile(input: unknown): ProductProfileValidation {
    if (!isRecord(input)) {
        return {
            ok: false,
            errors: [{ code: "not_object", field: "", message: "product profile must be a JSON object" }],
        };
    }
    const errors: ProductProfileError[] = [];
    for (const key of Object.keys(input).sort()) {
        if (!ROOT_KEY_SET.has(key)) {
            errors.push({ code: "unknown_key", field: key, message: `unknown key: ${key}` });
        }
    }
    const requireKey = (key: string): boolean => {
        if (!hasKey(input, key) || input[key] === undefined) {
            errors.push({ code: "missing_key", field: key, message: `missing required key: ${key}` });
            return false;
        }
        return true;
    };
    if (requireKey("schema")) {
        if (input["schema"] !== PRODUCT_PROFILE_SCHEMA) {
            errors.push({ code: "invalid_schema", field: "schema", message: "schema must be 1" });
        }
    }
    if (requireKey("id")) {
        const id = input["id"];
        if (typeof id !== "string" || !ID_PATTERN.test(id)) {
            errors.push({ code: "invalid_id", field: "id", message: "id must be kebab-case" });
        }
    }
    if (requireKey("appId")) {
        const appId = input["appId"];
        if (typeof appId !== "string" || !APP_ID_PATTERN.test(appId)) {
            errors.push({ code: "invalid_app_id", field: "appId", message: "appId must be reverse-DNS" });
        }
    }
    if (requireKey("productName")) {
        const productName = input["productName"];
        if (typeof productName !== "string" || productName.trim().length === 0) {
            errors.push({ code: "invalid_product_name", field: "productName", message: "productName must be a non-empty string" });
        }
    }
    if (requireKey("executableName")) {
        const executableName = input["executableName"];
        if (typeof executableName !== "string" || !EXECUTABLE_NAME_PATTERN.test(executableName)) {
            errors.push({
                code: "invalid_executable_name",
                field: "executableName",
                message: "executableName must match [a-z0-9-]+",
            });
        }
    }
    if (requireKey("description")) {
        if (typeof input["description"] !== "string") {
            errors.push({ code: "invalid_description", field: "description", message: "description must be a string" });
        }
    }
    if (requireKey("linuxCategory")) {
        if (typeof input["linuxCategory"] !== "string") {
            errors.push({ code: "invalid_linux_category", field: "linuxCategory", message: "linuxCategory must be a string" });
        }
    }
    if (requireKey("server")) {
        validateServer(input["server"], errors);
    }
    if (errors.length > 0) {
        return { ok: false, errors };
    }
    return { ok: true, profile: input as unknown as ProductProfile };
}
