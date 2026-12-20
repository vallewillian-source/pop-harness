import { appendFileSync, existsSync, mkdirSync, renameSync, rmSync, statSync } from "node:fs";
import { dirname } from "node:path";

export const DEFAULT_LOG_MAX_BYTES = 10 * 1024 * 1024;
export const DEFAULT_LOG_MAX_FILES = 3;
export const DEFAULT_RECENT_LOG_LINES = 40;
export const REDACTED_VALUE = "[redacted]";

const SECRET_NAME =
    "[A-Za-z0-9_.-]*(?:api[_-]?key|apikey|access[_-]?key|secret[_-]?key|private[_-]?key|cipher[_-]?key|signing[_-]?key|llm[_-]?key|token|secret|password|passwd|authorization|credential)[A-Za-z0-9_.-]*";

const JSON_SECRET_PATTERN = new RegExp(`("${SECRET_NAME}"\\s*:\\s*)"[^"]*"`, "gi");
const SINGLE_QUOTED_SECRET_PATTERN = new RegExp(`('${SECRET_NAME}'\\s*:\\s*)'[^']*'`, "gi");
const AUTHORIZATION_PATTERN =
    /\b(proxy-authorization|authorization)(["']?\s*[:=]\s*)(?:(?:bearer|basic)\s+)?[^\s"',;&}]+/gi;
const BEARER_PATTERN = /\b(bearer|basic)\s+[A-Za-z0-9._~+/=-]+/gi;
const KEY_VALUE_PATTERN = new RegExp(`\\b(${SECRET_NAME})(\\s*[:=]\\s*)(?:"[^"]*"|'[^']*'|[^\\s,;&}]+)`, "gi");
const PRIVATE_KEY_PATTERN = /-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----/g;
const JWT_PATTERN = /\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b/g;

function normalizeSecretValues(values: Iterable<string> | undefined): string[] {
    if (values === undefined) {
        return [];
    }
    const unique = new Set<string>();
    for (const value of values) {
        if (typeof value === "string" && value.length > 0) {
            unique.add(value);
        }
    }
    return [...unique].sort((left, right) => right.length - left.length);
}

export function redactSecrets(text: string, secretValues?: Iterable<string>): string {
    let output = text;
    for (const secret of normalizeSecretValues(secretValues)) {
        output = output.split(secret).join(REDACTED_VALUE);
    }
    output = output.replace(PRIVATE_KEY_PATTERN, REDACTED_VALUE);
    output = output.replace(JWT_PATTERN, REDACTED_VALUE);
    output = output.replace(JSON_SECRET_PATTERN, `$1"${REDACTED_VALUE}"`);
    output = output.replace(SINGLE_QUOTED_SECRET_PATTERN, `$1'${REDACTED_VALUE}'`);
    output = output.replace(AUTHORIZATION_PATTERN, `$1$2${REDACTED_VALUE}`);
    output = output.replace(BEARER_PATTERN, `$1 ${REDACTED_VALUE}`);
    output = output.replace(KEY_VALUE_PATTERN, `$1$2${REDACTED_VALUE}`);
    return output;
}

function fileSize(path: string): number {
    try {
        return statSync(path).size;
    } catch {
        return 0;
    }
}

export type ServerLogOptions = {
    logPath: string;
    maxBytes?: number;
    maxFiles?: number;
    recentLines?: number;
    secretValues?: Iterable<string>;
};

export class ServerLog {
    private readonly logPath: string;
    private readonly maxBytes: number;
    private readonly maxFiles: number;
    private readonly recentLimit: number;
    private readonly recent: string[] = [];
    private secretValues: string[];
    private size: number;

    constructor(options: ServerLogOptions) {
        this.logPath = options.logPath;
        this.maxBytes = options.maxBytes ?? DEFAULT_LOG_MAX_BYTES;
        this.maxFiles = options.maxFiles ?? DEFAULT_LOG_MAX_FILES;
        this.recentLimit = options.recentLines ?? DEFAULT_RECENT_LOG_LINES;
        this.secretValues = normalizeSecretValues(options.secretValues);
        try {
            mkdirSync(dirname(this.logPath), { recursive: true, mode: 0o700 });
        } catch {
            void 0;
        }
        this.size = fileSize(this.logPath);
    }

    setSecretValues(values: Iterable<string>): void {
        this.secretValues = normalizeSecretValues(values);
    }

    appendLine(line: string): void {
        const redacted = redactSecrets(line, this.secretValues);
        if (redacted.length === 0) {
            return;
        }
        this.recent.push(redacted);
        if (this.recent.length > this.recentLimit) {
            this.recent.splice(0, this.recent.length - this.recentLimit);
        }
        const data = `${redacted}\n`;
        const bytes = Buffer.byteLength(data, "utf8");
        try {
            if (this.size > 0 && this.size + bytes > this.maxBytes) {
                this.rotate();
            }
            appendFileSync(this.logPath, data, { encoding: "utf8", mode: 0o600 });
            this.size += bytes;
        } catch {
            this.size = fileSize(this.logPath);
        }
    }

    append(text: string): void {
        const parts = text.split(/\r?\n/);
        for (const part of parts) {
            if (part !== "") {
                this.appendLine(part);
            }
        }
    }

    recentLines(limit: number = this.recentLimit): string[] {
        const bounded = Math.max(0, limit);
        return bounded === 0 ? [] : this.recent.slice(-bounded);
    }

    private rotate(): void {
        try {
            if (this.maxFiles <= 1) {
                rmSync(this.logPath, { force: true });
                this.size = 0;
                return;
            }
            rmSync(`${this.logPath}.${this.maxFiles - 1}`, { force: true });
            for (let index = this.maxFiles - 2; index >= 1; index -= 1) {
                const source = `${this.logPath}.${index}`;
                if (existsSync(source)) {
                    renameSync(source, `${this.logPath}.${index + 1}`);
                }
            }
            if (existsSync(this.logPath)) {
                renameSync(this.logPath, `${this.logPath}.1`);
            }
            this.size = 0;
        } catch {
            this.size = fileSize(this.logPath);
        }
    }
}

export function createServerLog(options: ServerLogOptions): ServerLog {
    return new ServerLog(options);
}
