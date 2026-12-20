import { mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import {
    CIPHER_KEY_BYTES,
    SECRETS_FILE_MODE,
    SECRETS_REDACTED,
    ensureSecrets,
    generateCipherKey,
    isValidCipherKey,
    loadSecrets,
    redactSecrets,
    resolveSecretsBackend,
    saveSecrets,
    updateSecrets,
    type SafeStorageAdapter,
} from "./secrets.js";

function createSafeStorage(options: {
    available?: boolean;
    selectedBackend?: string;
    failEncrypt?: boolean;
    failDecrypt?: boolean;
} = {}): SafeStorageAdapter {
    const available = options.available ?? true;
    const selectedBackend = options.selectedBackend ?? "gnome_libsecret";
    return {
        isEncryptionAvailable: () => available,
        getSelectedStorageBackend: () => selectedBackend,
        encryptString: (plainText: string) => {
            if (options.failEncrypt === true) {
                throw new Error("encryption failed");
            }
            return Buffer.from(`sealed:${Buffer.from(plainText, "utf8").toString("base64")}`, "utf8");
        },
        decryptString: (encrypted: Buffer) => {
            if (options.failDecrypt === true) {
                throw new Error("decryption failed");
            }
            const text = encrypted.toString("utf8");
            if (!text.startsWith("sealed:")) {
                throw new Error("not sealed");
            }
            return Buffer.from(text.slice(7), "base64").toString("utf8");
        },
    };
}

const folders: string[] = [];

function tempFolder(): string {
    const folder = mkdtempSync(join(tmpdir(), "poph-secrets-"));
    folders.push(folder);
    return folder;
}

afterEach(() => {
    while (folders.length > 0) {
        const folder = folders.pop();
        if (folder !== undefined) {
            rmSync(folder, { recursive: true, force: true });
        }
    }
});

describe("cipher key", () => {
    it("is 32 random bytes as base64", () => {
        const key = generateCipherKey();
        expect(isValidCipherKey(key)).toBe(true);
        expect(Buffer.from(key, "base64")).toHaveLength(CIPHER_KEY_BYTES);
        expect(generateCipherKey()).not.toBe(key);
    });

    it("rejects malformed keys", () => {
        expect(isValidCipherKey("")).toBe(false);
        expect(isValidCipherKey("short")).toBe(false);
        expect(isValidCipherKey("x".repeat(44))).toBe(false);
        expect(isValidCipherKey(123)).toBe(false);
    });
});

describe("secrets backend", () => {
    it("uses safe_storage when encryption is available with a real keyring", () => {
        expect(resolveSecretsBackend(createSafeStorage())).toBe("safe_storage");
    });

    it("falls back to file_0600 when safeStorage is unavailable or basic_text", () => {
        expect(resolveSecretsBackend(null)).toBe("file_0600");
        expect(resolveSecretsBackend(createSafeStorage({ available: false }))).toBe("file_0600");
        expect(resolveSecretsBackend(createSafeStorage({ selectedBackend: "basic_text" }))).toBe(
            "file_0600",
        );
    });

    it("falls back when the backend probe throws", () => {
        const adapter: SafeStorageAdapter = {
            isEncryptionAvailable: () => true,
            getSelectedStorageBackend: () => {
                throw new Error("probe failed");
            },
            encryptString: (text) => Buffer.from(text),
            decryptString: (buffer) => buffer.toString("utf8"),
        };
        expect(resolveSecretsBackend(adapter)).toBe("file_0600");
    });
});

describe("ensureSecrets", () => {
    it("creates an encrypted secrets.bin with 0600 permissions", () => {
        const path = join(tempFolder(), "secrets.bin");
        const safeStorage = createSafeStorage();
        const ensured = ensureSecrets(path, { safeStorage, defaultLlmKey: "sk-default" });
        expect(ensured.ok).toBe(true);
        if (!ensured.ok) {
            return;
        }
        expect(ensured.created).toBe(true);
        expect(ensured.backend).toBe("safe_storage");
        expect(ensured.fallbackNotice).toBe(false);
        expect(isValidCipherKey(ensured.record.cipherKey)).toBe(true);
        expect(ensured.record.llmKey).toBe("sk-default");
        expect(ensured.record.adminToken).toBeNull();
        expect(statSync(path).mode & 0o777).toBe(SECRETS_FILE_MODE);
        const contents = readFileSync(path, "utf8");
        expect(contents).not.toContain(ensured.record.cipherKey);
        expect(contents).not.toContain("sk-default");
        const loaded = loadSecrets(path, { safeStorage });
        expect(loaded).toEqual({
            ok: true,
            record: ensured.record,
            backend: "safe_storage",
            fallbackNotice: false,
        });
    });

    it("creates a 0600 fallback file when safeStorage is unavailable", () => {
        const path = join(tempFolder(), "secrets.bin");
        const ensured = ensureSecrets(path, { safeStorage: null });
        expect(ensured.ok).toBe(true);
        if (!ensured.ok) {
            return;
        }
        expect(ensured.backend).toBe("file_0600");
        expect(ensured.fallbackNotice).toBe(true);
        expect(statSync(path).mode & 0o777).toBe(SECRETS_FILE_MODE);
        const envelope = JSON.parse(readFileSync(path, "utf8")) as { backend: string };
        expect(envelope.backend).toBe("file_0600");
        const loaded = loadSecrets(path, { safeStorage: null });
        expect(loaded).toEqual({
            ok: true,
            record: ensured.record,
            backend: "file_0600",
            fallbackNotice: true,
        });
    });

    it("uses the 0600 fallback on a Linux basic_text backend", () => {
        const path = join(tempFolder(), "secrets.bin");
        const ensured = ensureSecrets(path, {
            safeStorage: createSafeStorage({ selectedBackend: "basic_text" }),
        });
        expect(ensured.ok).toBe(true);
        if (ensured.ok) {
            expect(ensured.backend).toBe("file_0600");
            expect(ensured.fallbackNotice).toBe(true);
        }
    });

    it("falls back when encryption throws", () => {
        const path = join(tempFolder(), "secrets.bin");
        const ensured = ensureSecrets(path, { safeStorage: createSafeStorage({ failEncrypt: true }) });
        expect(ensured.ok).toBe(true);
        if (ensured.ok) {
            expect(ensured.backend).toBe("file_0600");
            expect(ensured.fallbackNotice).toBe(true);
        }
    });

    it("generates the cipher key once and never rotates it", () => {
        const path = join(tempFolder(), "secrets.bin");
        const bytes = Buffer.alloc(CIPHER_KEY_BYTES, 7);
        const first = ensureSecrets(path, {
            safeStorage: createSafeStorage(),
            random: () => bytes,
        });
        expect(first.ok).toBe(true);
        if (!first.ok) {
            return;
        }
        const before = readFileSync(path, "utf8");
        const second = ensureSecrets(path, {
            safeStorage: createSafeStorage(),
            random: () => Buffer.alloc(CIPHER_KEY_BYTES, 9),
        });
        expect(second.ok).toBe(true);
        if (!second.ok) {
            return;
        }
        expect(second.created).toBe(false);
        expect(second.record.cipherKey).toBe(first.record.cipherKey);
        expect(readFileSync(path, "utf8")).toBe(before);
    });

    it("refuses to regenerate when an encrypted file cannot be decrypted", () => {
        const path = join(tempFolder(), "secrets.bin");
        const first = ensureSecrets(path, { safeStorage: createSafeStorage() });
        expect(first.ok).toBe(true);
        const before = readFileSync(path, "utf8");
        const second = ensureSecrets(path, { safeStorage: null });
        expect(second).toEqual({
            ok: false,
            code: "secrets_unreadable",
            message: "secrets.bin could not be decrypted",
        });
        expect(readFileSync(path, "utf8")).toBe(before);
    });

    it("refuses an encrypted file when decryption fails", () => {
        const path = join(tempFolder(), "secrets.bin");
        expect(ensureSecrets(path, { safeStorage: createSafeStorage() }).ok).toBe(true);
        const loaded = loadSecrets(path, { safeStorage: createSafeStorage({ failDecrypt: true }) });
        expect(loaded).toEqual({
            ok: false,
            code: "secrets_unreadable",
            message: "secrets.bin could not be decrypted",
        });
    });
});

describe("secrets updates", () => {
    it("stores the LLM key and admin token while preserving the cipher key", () => {
        const path = join(tempFolder(), "secrets.bin");
        const safeStorage = createSafeStorage();
        const ensured = ensureSecrets(path, { safeStorage });
        expect(ensured.ok).toBe(true);
        if (!ensured.ok) {
            return;
        }
        const llm = updateSecrets(path, { llmKey: "sk-llm-secret" }, { safeStorage });
        expect(llm.ok).toBe(true);
        if (!llm.ok) {
            return;
        }
        expect(llm.record.cipherKey).toBe(ensured.record.cipherKey);
        expect(llm.record.llmKey).toBe("sk-llm-secret");
        expect(llm.record.adminToken).toBeNull();
        const token = updateSecrets(path, { adminToken: "poph_admin_secret" }, { safeStorage });
        expect(token.ok).toBe(true);
        if (!token.ok) {
            return;
        }
        expect(token.record.cipherKey).toBe(ensured.record.cipherKey);
        expect(token.record.llmKey).toBe("sk-llm-secret");
        expect(token.record.adminToken).toBe("poph_admin_secret");
        expect(token.backend).toBe("safe_storage");
        const contents = readFileSync(path, "utf8");
        expect(contents).not.toContain("sk-llm-secret");
        expect(contents).not.toContain("poph_admin_secret");
        expect(contents).not.toContain(ensured.record.cipherKey);
        const loaded = loadSecrets(path, { safeStorage });
        expect(loaded.ok).toBe(true);
        if (loaded.ok) {
            expect(loaded.record).toEqual({
                cipherKey: ensured.record.cipherKey,
                llmKey: "sk-llm-secret",
                adminToken: "poph_admin_secret",
            });
        }
    });

    it("clears an optional secret with null", () => {
        const path = join(tempFolder(), "secrets.bin");
        ensureSecrets(path, { safeStorage: null, defaultLlmKey: "sk-old" });
        const updated = updateSecrets(path, { llmKey: null }, { safeStorage: null });
        expect(updated.ok).toBe(true);
        if (updated.ok) {
            expect(updated.record.llmKey).toBeNull();
        }
    });

    it("reports a missing file on update and load", () => {
        const path = join(tempFolder(), "missing.bin");
        expect(loadSecrets(path, { safeStorage: null })).toEqual({
            ok: false,
            code: "secrets_missing",
            message: "secrets.bin does not exist",
        });
        expect(updateSecrets(path, { llmKey: "x" }, { safeStorage: null })).toEqual({
            ok: false,
            code: "secrets_missing",
            message: "secrets.bin does not exist",
        });
    });

    it("rejects malformed files without exposing content", () => {
        const path = join(tempFolder(), "secrets.bin");
        writeFileSync(path, "not json");
        expect(loadSecrets(path, { safeStorage: null })).toEqual({
            ok: false,
            code: "invalid_secrets",
            message: "secrets.bin has an invalid format",
        });
        writeFileSync(path, JSON.stringify({ schema: 1, backend: "file_0600", payload: "e30=" }));
        expect(loadSecrets(path, { safeStorage: null })).toEqual({
            ok: false,
            code: "invalid_secrets",
            message: "secrets.bin has an invalid format",
        });
    });

    it("rejects saving an invalid cipher key", () => {
        const path = join(tempFolder(), "secrets.bin");
        const saved = saveSecrets(path, { cipherKey: "bad", llmKey: null, adminToken: null });
        expect(saved).toEqual({
            ok: false,
            code: "invalid_secrets",
            message: "secrets.bin has an invalid format",
        });
    });
});

describe("redactSecrets", () => {
    it("replaces every secret value, longest first", () => {
        const text = "cipher abcdef token abcdef-123 and key sk-key";
        expect(redactSecrets(text, ["abcdef", "abcdef-123", "sk-key", null, ""])).toBe(
            `cipher ${SECRETS_REDACTED} token ${SECRETS_REDACTED} and key ${SECRETS_REDACTED}`,
        );
    });

    it("leaves text without secrets unchanged", () => {
        expect(redactSecrets("plain output", ["sk-key"])).toBe("plain output");
        expect(redactSecrets("plain output", [])).toBe("plain output");
    });
});
