import { randomBytes } from "node:crypto";
import {
    chmodSync,
    closeSync,
    existsSync,
    fsyncSync,
    mkdirSync,
    openSync,
    readFileSync,
    renameSync,
    unlinkSync,
    writeFileSync,
} from "node:fs";
import { dirname } from "node:path";

export const SECRETS_SCHEMA = 1;

export const SECRETS_BACKEND_SAFE_STORAGE = "safe_storage";

export const SECRETS_BACKEND_FILE = "file_0600";

export const CIPHER_KEY_BYTES = 32;

export const SECRETS_FILE_MODE = 0o600;

export const SECRETS_DIR_MODE = 0o700;

export const SECRETS_REDACTED = "[hidden]";

export type SecretsBackend = "safe_storage" | "file_0600";

export type SafeStorageAdapter = {
    isEncryptionAvailable(): boolean;
    getSelectedStorageBackend?: () => string;
    encryptString(plainText: string): Buffer;
    decryptString(encrypted: Buffer): string;
};

export type SecretsRecord = {
    cipherKey: string;
    llmKey: string | null;
    adminToken: string | null;
};

export type SecretsErrorCode =
    | "secrets_missing"
    | "secrets_unreadable"
    | "invalid_secrets"
    | "write_failed";

export type SecretsFailure = {
    ok: false;
    code: SecretsErrorCode;
    message: string;
};

export type SecretsLoaded = {
    record: SecretsRecord;
    backend: SecretsBackend;
    fallbackNotice: boolean;
};

export type SecretsLoadResult = ({ ok: true } & SecretsLoaded) | SecretsFailure;

export type SecretsEnsureResult = ({ ok: true; created: boolean } & SecretsLoaded) | SecretsFailure;

export type SecretsSaveResult =
    | { ok: true; backend: SecretsBackend; fallbackNotice: boolean }
    | SecretsFailure;

export type SecretsUpdateResult = ({ ok: true } & SecretsLoaded) | SecretsFailure;

export type SecretsOptions = {
    safeStorage?: SafeStorageAdapter | null;
};

export type EnsureSecretsOptions = SecretsOptions & {
    random?: (size: number) => Buffer;
    defaultLlmKey?: string | null;
};

export type SecretsPatch = {
    llmKey?: string | null;
    adminToken?: string | null;
};

type SecretsEnvelope = {
    schema: number;
    backend: SecretsBackend;
    payload: string;
};

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

function normalizeOptional(value: string | null | undefined): string | null {
    if (typeof value !== "string") {
        return null;
    }
    return value === "" ? null : value;
}

export function generateCipherKey(random: (size: number) => Buffer = randomBytes): string {
    return random(CIPHER_KEY_BYTES).toString("base64");
}

export function isValidCipherKey(value: unknown): value is string {
    if (typeof value !== "string" || value.length === 0) {
        return false;
    }
    const decoded = Buffer.from(value, "base64");
    return decoded.length === CIPHER_KEY_BYTES && decoded.toString("base64") === value;
}

export function resolveSecretsBackend(safeStorage?: SafeStorageAdapter | null): SecretsBackend {
    if (safeStorage === null || safeStorage === undefined) {
        return SECRETS_BACKEND_FILE;
    }
    try {
        if (!safeStorage.isEncryptionAvailable()) {
            return SECRETS_BACKEND_FILE;
        }
        if (typeof safeStorage.getSelectedStorageBackend === "function") {
            const selected = safeStorage.getSelectedStorageBackend();
            if (selected === "basic_text") {
                return SECRETS_BACKEND_FILE;
            }
        }
    } catch {
        return SECRETS_BACKEND_FILE;
    }
    return SECRETS_BACKEND_SAFE_STORAGE;
}

function parseRecord(text: string): SecretsRecord | null {
    let parsed: unknown;
    try {
        parsed = JSON.parse(text);
    } catch {
        return null;
    }
    if (!isRecord(parsed)) {
        return null;
    }
    const cipherKey = parsed["cipherKey"];
    if (!isValidCipherKey(cipherKey)) {
        return null;
    }
    const rawLlmKey = parsed["llmKey"];
    const rawAdminToken = parsed["adminToken"];
    if (rawLlmKey !== undefined && rawLlmKey !== null && typeof rawLlmKey !== "string") {
        return null;
    }
    if (rawAdminToken !== undefined && rawAdminToken !== null && typeof rawAdminToken !== "string") {
        return null;
    }
    return {
        cipherKey,
        llmKey: normalizeOptional(rawLlmKey as string | null | undefined),
        adminToken: normalizeOptional(rawAdminToken as string | null | undefined),
    };
}

function parseEnvelope(text: string): SecretsEnvelope | null {
    let parsed: unknown;
    try {
        parsed = JSON.parse(text);
    } catch {
        return null;
    }
    if (!isRecord(parsed)) {
        return null;
    }
    if (parsed["schema"] !== SECRETS_SCHEMA) {
        return null;
    }
    const backend = parsed["backend"];
    if (backend !== SECRETS_BACKEND_SAFE_STORAGE && backend !== SECRETS_BACKEND_FILE) {
        return null;
    }
    const payload = parsed["payload"];
    if (typeof payload !== "string" || payload === "") {
        return null;
    }
    return { schema: SECRETS_SCHEMA, backend, payload };
}

function invalidSecrets(): SecretsFailure {
    return { ok: false, code: "invalid_secrets", message: "secrets.bin has an invalid format" };
}

function unreadableSecrets(): SecretsFailure {
    return { ok: false, code: "secrets_unreadable", message: "secrets.bin could not be decrypted" };
}

export function loadSecrets(path: string, options: SecretsOptions = {}): SecretsLoadResult {
    let raw: string;
    try {
        raw = readFileSync(path, "utf8");
    } catch (error) {
        const code = isRecord(error) ? error["code"] : undefined;
        if (code === "ENOENT") {
            return { ok: false, code: "secrets_missing", message: "secrets.bin does not exist" };
        }
        return { ok: false, code: "secrets_unreadable", message: "secrets.bin could not be read" };
    }
    const envelope = parseEnvelope(raw);
    if (envelope === null) {
        return invalidSecrets();
    }
    const payloadBytes = Buffer.from(envelope.payload, "base64");
    let plaintext: string;
    if (envelope.backend === SECRETS_BACKEND_SAFE_STORAGE) {
        const safeStorage = options.safeStorage ?? null;
        if (safeStorage === null) {
            return unreadableSecrets();
        }
        try {
            if (!safeStorage.isEncryptionAvailable()) {
                return unreadableSecrets();
            }
            plaintext = safeStorage.decryptString(payloadBytes);
        } catch {
            return unreadableSecrets();
        }
    } else {
        plaintext = payloadBytes.toString("utf8");
    }
    const record = parseRecord(plaintext);
    if (record === null) {
        return invalidSecrets();
    }
    return {
        ok: true,
        record,
        backend: envelope.backend,
        fallbackNotice: envelope.backend === SECRETS_BACKEND_FILE,
    };
}

function buildEnvelope(
    record: SecretsRecord,
    safeStorage?: SafeStorageAdapter | null,
): { envelope: SecretsEnvelope; backend: SecretsBackend } {
    const plaintext = JSON.stringify(record);
    if (resolveSecretsBackend(safeStorage) === SECRETS_BACKEND_SAFE_STORAGE && safeStorage !== null && safeStorage !== undefined) {
        try {
            const encrypted = Buffer.from(safeStorage.encryptString(plaintext));
            return {
                envelope: {
                    schema: SECRETS_SCHEMA,
                    backend: SECRETS_BACKEND_SAFE_STORAGE,
                    payload: encrypted.toString("base64"),
                },
                backend: SECRETS_BACKEND_SAFE_STORAGE,
            };
        } catch {
            return {
                envelope: {
                    schema: SECRETS_SCHEMA,
                    backend: SECRETS_BACKEND_FILE,
                    payload: Buffer.from(plaintext, "utf8").toString("base64"),
                },
                backend: SECRETS_BACKEND_FILE,
            };
        }
    }
    return {
        envelope: {
            schema: SECRETS_SCHEMA,
            backend: SECRETS_BACKEND_FILE,
            payload: Buffer.from(plaintext, "utf8").toString("base64"),
        },
        backend: SECRETS_BACKEND_FILE,
    };
}

function writeSecretsFile(path: string, content: string): boolean {
    const folder = dirname(path);
    const temporary = `${path}.tmp-${process.pid}-${Date.now()}-${randomBytes(4).toString("hex")}`;
    try {
        mkdirSync(folder, { recursive: true, mode: SECRETS_DIR_MODE });
        const fd = openSync(temporary, "wx", SECRETS_FILE_MODE);
        try {
            writeFileSync(fd, content, "utf8");
            fsyncSync(fd);
        } finally {
            closeSync(fd);
        }
        chmodSync(temporary, SECRETS_FILE_MODE);
        renameSync(temporary, path);
        chmodSync(path, SECRETS_FILE_MODE);
        return true;
    } catch {
        try {
            if (existsSync(temporary)) {
                unlinkSync(temporary);
            }
        } catch {
            void 0;
        }
        return false;
    }
}

export function saveSecrets(
    path: string,
    record: SecretsRecord,
    options: SecretsOptions = {},
): SecretsSaveResult {
    if (!isValidCipherKey(record.cipherKey)) {
        return invalidSecrets();
    }
    const normalized: SecretsRecord = {
        cipherKey: record.cipherKey,
        llmKey: normalizeOptional(record.llmKey),
        adminToken: normalizeOptional(record.adminToken),
    };
    const { envelope, backend } = buildEnvelope(normalized, options.safeStorage ?? null);
    if (!writeSecretsFile(path, `${JSON.stringify(envelope, null, 2)}\n`)) {
        return { ok: false, code: "write_failed", message: "secrets.bin could not be written" };
    }
    return { ok: true, backend, fallbackNotice: backend === SECRETS_BACKEND_FILE };
}

export function ensureSecrets(path: string, options: EnsureSecretsOptions = {}): SecretsEnsureResult {
    if (existsSync(path)) {
        const loaded = loadSecrets(path, options);
        if (!loaded.ok) {
            return loaded;
        }
        return { ...loaded, created: false };
    }
    const random = options.random ?? randomBytes;
    const record: SecretsRecord = {
        cipherKey: generateCipherKey(random),
        llmKey: normalizeOptional(options.defaultLlmKey),
        adminToken: null,
    };
    const saved = saveSecrets(path, record, { safeStorage: options.safeStorage ?? null });
    if (!saved.ok) {
        return saved;
    }
    return {
        ok: true,
        created: true,
        record,
        backend: saved.backend,
        fallbackNotice: saved.fallbackNotice,
    };
}

export function updateSecrets(
    path: string,
    patch: SecretsPatch,
    options: SecretsOptions = {},
): SecretsUpdateResult {
    const loaded = loadSecrets(path, options);
    if (!loaded.ok) {
        return loaded;
    }
    const next: SecretsRecord = {
        cipherKey: loaded.record.cipherKey,
        llmKey: patch.llmKey !== undefined ? normalizeOptional(patch.llmKey) : loaded.record.llmKey,
        adminToken:
            patch.adminToken !== undefined ? normalizeOptional(patch.adminToken) : loaded.record.adminToken,
    };
    const saved = saveSecrets(path, next, options);
    if (!saved.ok) {
        return saved;
    }
    return {
        ok: true,
        record: next,
        backend: saved.backend,
        fallbackNotice: saved.fallbackNotice,
    };
}

export function redactSecrets(text: string, values: readonly (string | null | undefined)[]): string {
    const unique = Array.from(
        new Set(
            values.filter((value): value is string => typeof value === "string" && value.length > 0),
        ),
    ).sort((left, right) => right.length - left.length);
    let output = text;
    for (const value of unique) {
        if (output.includes(value)) {
            output = output.split(value).join(SECRETS_REDACTED);
        }
    }
    return output;
}
