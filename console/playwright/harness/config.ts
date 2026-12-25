import { isAbsolute } from "node:path";
import { assertDataDirectoryAllowed, assertNotLocalStackPath, assertPortAllowed } from "./guards";

export interface GlobalTokenInput {
    label: string;
    hash: string;
}

export interface PophTomlOptions {
    port: number;
    baseUrl: string;
    dataDir: string;
    modelsDir: string | null;
    llmUrl: string;
    llmModel: string;
    llmKeyEnv: string;
    evolutionUrl: string | null;
    jwksFile: string;
    issuer: string;
    audience: string;
    globalToken: GlobalTokenInput;
    assistant: boolean;
    assistantInstructionsFile: string | null;
    pluginProgram: string | null;
    popAuth?: boolean;
    transcriptionUrl?: string | null;
    withoutModel?: boolean;
    transcriptionKeyEnv?: string;
    transcriptionModel?: string;
}

const ENV_NAME = /^[A-Za-z_][A-Za-z0-9_]*$/;

function tomlString(value: string): string {
    return JSON.stringify(value);
}

function requireAbsolute(path: string, label: string): void {
    if (!isAbsolute(path)) {
        throw new Error(`${label} must be an absolute path: ${path}`);
    }
}

function requireHttpUrl(value: string, label: string): string {
    const trimmed = value.trim().replace(/\/+$/, "");
    let parsed: URL;
    try {
        parsed = new URL(trimmed);
    } catch {
        throw new Error(`${label} is not a valid URL: ${value}`);
    }
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
        throw new Error(`${label} must use http or https: ${value}`);
    }
    return trimmed;
}

export function buildPophToml(options: PophTomlOptions): string {
    assertPortAllowed(options.port);
    assertDataDirectoryAllowed(options.dataDir);
    requireAbsolute(options.dataDir, "data directory");
    if (options.modelsDir !== null) {
        requireAbsolute(options.modelsDir, "models directory");
        assertNotLocalStackPath(options.modelsDir, "models directory");
    }
    requireAbsolute(options.jwksFile, "jwks file");
    assertNotLocalStackPath(options.jwksFile, "jwks file");
    if (options.pluginProgram !== null) {
        requireAbsolute(options.pluginProgram, "plugin program");
        assertNotLocalStackPath(options.pluginProgram, "plugin program");
    }
    if (options.assistant && options.assistantInstructionsFile === null) {
        throw new Error("assistant instructions file is required when the assistant is enabled");
    }
    if (options.assistantInstructionsFile !== null) {
        requireAbsolute(options.assistantInstructionsFile, "assistant instructions file");
        assertNotLocalStackPath(options.assistantInstructionsFile, "assistant instructions file");
    }
    if (options.issuer.trim() === "") {
        throw new Error("issuer is required");
    }
    if (options.audience.trim() === "") {
        throw new Error("audience is required");
    }
    if (options.llmModel.trim() === "") {
        throw new Error("llm model is required");
    }
    if (!ENV_NAME.test(options.llmKeyEnv)) {
        throw new Error(`invalid llm key env name: ${options.llmKeyEnv}`);
    }
    if (options.globalToken.hash.trim() === "") {
        throw new Error("global token hash is required");
    }
    const llmUrlBase = requireHttpUrl(options.llmUrl, "llm url");
    const evolutionUrlBase =
        options.evolutionUrl === null ? null : requireHttpUrl(options.evolutionUrl, "evolution url");
    const lines: string[] = [];
    lines.push("[server]");
    lines.push('address = "127.0.0.1"');
    lines.push(`port = ${options.port}`);
    lines.push("");
    lines.push("[data]");
    lines.push(`directory = ${tomlString(options.dataDir)}`);
    if (options.modelsDir !== null) {
        lines.push(`models = ${tomlString(options.modelsDir)}`);
    }
    lines.push("");
    lines.push("[log]");
    lines.push('level = "info"');
    lines.push('format = "readable"');
    lines.push("");
    lines.push("[llm]");
    lines.push('provider = "openai_compativel"');
    if (options.withoutModel !== true) {
        lines.push(`url_base = ${tomlString(llmUrlBase)}`);
    }
    lines.push(`key_env = ${tomlString(options.llmKeyEnv)}`);
    lines.push("model_turn_refusal = false");
    if (options.withoutModel !== true) {
        lines.push(`model = ${tomlString(options.llmModel)}`);
    }
    lines.push("timeout_seconds = 30");
    lines.push("retries = 0");
    lines.push("simultaneous = 4");
    lines.push("temperature = 0.0");
    lines.push("max_output_tokens = 512");
    lines.push("");
    lines.push("[turn]");
    lines.push("dispatch_interval_ms = 200");
    lines.push("");
    lines.push("[jev]");
    lines.push("active = false");
    lines.push("");
    lines.push("[flows]");
    lines.push("active = false");
    lines.push("");
    lines.push("[auth]");
    lines.push('mode = "token+external"');
    lines.push(`pop_auth = ${options.popAuth === true ? "true" : "false"}`);
    lines.push("");
    lines.push("[auth.external]");
    lines.push(`issuer = ${tomlString(options.issuer)}`);
    lines.push(`audience = ${tomlString(options.audience)}`);
    lines.push(`jwks_file = ${tomlString(options.jwksFile)}`);
    lines.push('org_claim = "org_id"');
    lines.push('roles_claim = "roles"');
    lines.push('scope_claim = "scope"');
    lines.push('name_claim = "name"');
    lines.push("clock_skew_seconds = 60");
    lines.push("");
    lines.push("[auth.external.levels]");
    lines.push('viewer = "read"');
    lines.push('operator = "write"');
    lines.push('manager = "write"');
    lines.push('admin = "admin"');
    lines.push('owner = "admin"');
    lines.push("");
    lines.push("[ui]");
    lines.push('default_locale = "en-US"');
    lines.push("");
    lines.push("[media]");
    lines.push('backend = "disk"');
    lines.push("");
    if (options.transcriptionUrl !== undefined && options.transcriptionUrl !== null) {
        const transcriptionUrl = requireHttpUrl(options.transcriptionUrl, "transcription url");
        const transcriptionKeyEnv = options.transcriptionKeyEnv ?? "POPH_E2E_TRANSCRIPTION_KEY";
        if (!ENV_NAME.test(transcriptionKeyEnv)) {
            throw new Error(`invalid transcription key env name: ${transcriptionKeyEnv}`);
        }
        lines.push("[transcription]");
        lines.push(`url_base = ${tomlString(transcriptionUrl)}`);
        lines.push(`key_env = ${tomlString(transcriptionKeyEnv)}`);
        lines.push(`model = ${tomlString(options.transcriptionModel ?? "e2e/whisper")}`);
        lines.push("max_seconds = 120");
        lines.push('language = ""');
        lines.push("zero_data_retention = true");
        lines.push("");
    }
    lines.push("[assistant]");
    lines.push(`enabled = ${options.assistant ? "true" : "false"}`);
    if (options.assistant && options.assistantInstructionsFile !== null) {
        lines.push(`instructions_file = ${tomlString(options.assistantInstructionsFile)}`);
    }
    if (evolutionUrlBase !== null) {
        lines.push("");
        lines.push("[evolution]");
        lines.push(`url_base = ${tomlString(evolutionUrlBase)}`);
        lines.push(`webhook_base_url = ${tomlString(options.baseUrl.replace(/\/+$/, ""))}`);
    }
    if (options.pluginProgram !== null) {
        lines.push("");
        lines.push("[[plugins.integrations]]");
        lines.push('kind = "eco"');
        lines.push(`program = ${tomlString(options.pluginProgram)}`);
    }
    lines.push("");
    lines.push("[admin]");
    lines.push("global_tokens = [");
    lines.push(
        `  { label = ${tomlString(options.globalToken.label)}, hash = ${tomlString(options.globalToken.hash)} },`,
    );
    lines.push("]");
    return `${lines.join("\n")}\n`;
}
