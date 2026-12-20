import {
    DEFAULT_GLOBAL_TOKEN_LABEL,
    DEFAULT_LLM_KEY_ENV,
    type LlmProviderInput,
} from "./types.js";

export type PophTomlInput = {
    address?: string;
    port: number;
    dataDirectory: string;
    defaultLocale: string;
    llm?: LlmProviderInput | null;
    globalTokenHash?: string | null;
    globalTokenLabel?: string | null;
};

export const DEFAULT_SERVER_ADDRESS = "127.0.0.1";

export function tomlString(value: string): string {
    let out = '"';
    for (const char of value) {
        const code = char.codePointAt(0) ?? 0;
        if (char === '"') {
            out += '\\"';
        } else if (char === "\\") {
            out += "\\\\";
        } else if (char === "\b") {
            out += "\\b";
        } else if (char === "\t") {
            out += "\\t";
        } else if (char === "\n") {
            out += "\\n";
        } else if (char === "\f") {
            out += "\\f";
        } else if (char === "\r") {
            out += "\\r";
        } else if (code < 0x20 || code === 0x7f) {
            out += `\\u${code.toString(16).padStart(4, "0")}`;
        } else {
            out += char;
        }
    }
    out += '"';
    return out;
}

export function renderPophToml(input: PophTomlInput): string {
    const lines: string[] = [];
    const address = input.address ?? DEFAULT_SERVER_ADDRESS;
    lines.push("[server]");
    lines.push(`address = ${tomlString(address)}`);
    lines.push(`port = ${input.port}`);
    lines.push("");
    lines.push("[data]");
    lines.push(`directory = ${tomlString(input.dataDirectory)}`);
    lines.push("");
    lines.push("[log]");
    lines.push('level = "info"');
    lines.push('format = "json"');
    lines.push("");
    if (input.llm !== null && input.llm !== undefined) {
        const keyEnv = input.llm.keyEnv ?? DEFAULT_LLM_KEY_ENV;
        lines.push("[llm]");
        lines.push('provider = "openai_compativel"');
        lines.push(`url_base = ${tomlString(input.llm.urlBase)}`);
        lines.push(`key_env = ${tomlString(keyEnv)}`);
        lines.push(`model = ${tomlString(input.llm.model)}`);
        lines.push("");
    }
    lines.push("[auth]");
    lines.push('mode = "token"');
    lines.push("");
    lines.push("[ui]");
    lines.push(`default_locale = ${tomlString(input.defaultLocale)}`);
    lines.push("");
    lines.push("[media]");
    lines.push('backend = "disk"');
    if (input.globalTokenHash !== null && input.globalTokenHash !== undefined && input.globalTokenHash !== "") {
        const label = input.globalTokenLabel ?? DEFAULT_GLOBAL_TOKEN_LABEL;
        lines.push("");
        lines.push("[admin]");
        lines.push("global_tokens = [");
        lines.push(`  { label = ${tomlString(label)}, hash = ${tomlString(input.globalTokenHash)} },`);
        lines.push("]");
    }
    return `${lines.join("\n")}\n`;
}
