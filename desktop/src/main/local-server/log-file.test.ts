import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import {
    DEFAULT_LOG_MAX_BYTES,
    DEFAULT_LOG_MAX_FILES,
    DEFAULT_RECENT_LOG_LINES,
    REDACTED_VALUE,
    ServerLog,
    redactSecrets,
} from "./log-file.js";

const roots: string[] = [];

function tempRoot(): string {
    const root = mkdtempSync(join(tmpdir(), "poph-log-file-"));
    roots.push(root);
    return root;
}

afterEach(() => {
    for (const root of roots.splice(0)) {
        rmSync(root, { recursive: true, force: true });
    }
});

describe("redactSecrets", () => {
    it("replaces exact secret values", () => {
        const text = "value exact-shared-secret-inside text";
        expect(redactSecrets(text, ["exact-shared-secret-inside"])).toBe(`value ${REDACTED_VALUE} text`);
    });

    it("redacts bearer tokens and authorization headers", () => {
        const header = redactSecrets("Authorization: Bearer abc.def-123456");
        expect(header).not.toContain("abc.def-123456");
        expect(header).toContain("Authorization");
        expect(header).toContain(REDACTED_VALUE);
        const bearer = redactSecrets("sent Bearer sk-live-99887766 back");
        expect(bearer).not.toContain("sk-live-99887766");
        expect(bearer).toContain(REDACTED_VALUE);
    });

    it("redacts json fields and key value assignments", () => {
        const json = redactSecrets('{"api_key":"secret-value-42","name":"demo"}');
        expect(json).not.toContain("secret-value-42");
        expect(json).toContain('"name":"demo"');
        expect(json).toContain(REDACTED_VALUE);
        const env = redactSecrets("POPH_CIPHER_KEY=supersecret-cipher token=abc123 password: hunter2");
        expect(env).not.toContain("supersecret-cipher");
        expect(env).not.toContain("abc123");
        expect(env).not.toContain("hunter2");
        expect(env).toContain(`POPH_CIPHER_KEY=${REDACTED_VALUE}`);
    });

    it("redacts jwt shaped tokens and private key blocks", () => {
        const jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abcdefghijklmnop";
        const text = redactSecrets(`jwt ${jwt} tail`);
        expect(text).not.toContain(jwt);
        expect(text).toContain(REDACTED_VALUE);
        const keyBlock = "-----BEGIN PRIVATE KEY-----\nrows\n-----END PRIVATE KEY-----";
        expect(redactSecrets(`before ${keyBlock} after`)).not.toContain("rows");
    });

    it("leaves plain text untouched", () => {
        expect(redactSecrets("server started on the loopback address")).toBe(
            "server started on the loopback address",
        );
    });
});

describe("ServerLog", () => {
    it("uses the documented defaults", () => {
        expect(DEFAULT_LOG_MAX_BYTES).toBe(10 * 1024 * 1024);
        expect(DEFAULT_LOG_MAX_FILES).toBe(3);
        expect(DEFAULT_RECENT_LOG_LINES).toBe(40);
    });

    it("writes redacted lines and keeps the latest lines in memory", () => {
        const root = tempRoot();
        const logPath = join(root, "logs", "poph.log");
        const log = new ServerLog({ logPath, secretValues: ["shared-secret-value"] });
        log.appendLine("first line");
        log.appendLine("secret is shared-secret-value here");
        log.appendLine("Authorization: Bearer token-123456789");
        const content = readFileSync(logPath, "utf8");
        expect(content).toContain("first line");
        expect(content).not.toContain("shared-secret-value");
        expect(content).not.toContain("token-123456789");
        expect(content).toContain(REDACTED_VALUE);
        expect(log.recentLines(2)).toHaveLength(2);
        expect(log.recentLines()).toHaveLength(3);
    });

    it("keeps only the latest forty lines by default", () => {
        const root = tempRoot();
        const log = new ServerLog({ logPath: join(root, "poph.log") });
        for (let index = 1; index <= 50; index += 1) {
            log.appendLine(`line-${index}`);
        }
        const recent = log.recentLines();
        expect(recent).toHaveLength(40);
        expect(recent[0]).toBe("line-11");
        expect(recent[39]).toBe("line-50");
    });

    it("rotates at the size limit and keeps three files", () => {
        const root = tempRoot();
        const log = new ServerLog({ logPath: join(root, "poph.log"), maxBytes: 50, maxFiles: 3 });
        for (let index = 1; index <= 10; index += 1) {
            log.appendLine(`line-${String(index).padStart(2, "0")}-${"x".repeat(14)}`);
        }
        const files = readdirSync(root).sort();
        expect(files).toEqual(["poph.log", "poph.log.1", "poph.log.2"]);
        expect(existsSync(join(root, "poph.log.3"))).toBe(false);
        const combined = files.map((name) => readFileSync(join(root, name), "utf8")).join("");
        expect(combined).not.toContain("line-01");
        expect(combined).not.toContain("line-03");
        expect(combined).toContain("line-05");
        expect(combined).toContain("line-09");
        expect(combined).toContain("line-10");
    });

    it("drops the oldest archive beyond the configured file count", () => {
        const root = tempRoot();
        const log = new ServerLog({ logPath: join(root, "poph.log"), maxBytes: 30, maxFiles: 2 });
        for (let index = 1; index <= 6; index += 1) {
            log.appendLine(`entry-${index}-${"y".repeat(8)}`);
        }
        const files = readdirSync(root).sort();
        expect(files).toEqual(["poph.log", "poph.log.1"]);
        const combined = files.map((name) => readFileSync(join(root, name), "utf8")).join("");
        expect(combined).not.toContain("entry-1-");
        expect(combined).toContain("entry-6-");
    });

    it("redacts exact values supplied through the setter", () => {
        const root = tempRoot();
        const log = new ServerLog({ logPath: join(root, "poph.log") });
        log.setSecretValues(["late-secret-value"]);
        log.appendLine("payload late-secret-value end");
        expect(readFileSync(join(root, "poph.log"), "utf8")).not.toContain("late-secret-value");
        expect(log.recentLines()[0]).toContain(REDACTED_VALUE);
    });
});
