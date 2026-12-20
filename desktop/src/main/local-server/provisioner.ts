import { spawn, type ChildProcess } from "node:child_process";
import { randomBytes } from "node:crypto";
import {
    accessSync,
    chmodSync,
    closeSync,
    constants,
    existsSync,
    fsyncSync,
    mkdirSync,
    openSync,
    readFileSync,
    renameSync,
    statSync,
    statfsSync,
    unlinkSync,
    writeFileSync,
} from "node:fs";
import { dirname, join } from "node:path";
import { buildChildEnv } from "./child-env.js";
import { renderPophToml, tomlString } from "./config-file.js";
import type { ServerPaths } from "./paths.js";
import { choosePort, isAllowedPort, isPortFree, type PortProbe } from "./port.js";
import {
    ensureSecrets,
    loadSecrets,
    redactSecrets,
    updateSecrets,
    type SafeStorageAdapter,
    type SecretsBackend,
    type SecretsFailure,
    type SecretsRecord,
} from "./secrets.js";
import {
    DEFAULT_GLOBAL_TOKEN_LABEL,
    DEFAULT_LLM_KEY_ENV,
    PROVISION_STEP_IDS,
    emptyLocalServerState,
    type LocalServerState,
    type ProvisionStepId,
} from "./types.js";

export const DEFAULT_MIN_FREE_DISK_BYTES = 1024 * 1024 * 1024;

export const DEFAULT_COMMAND_TIMEOUT_MS = 120_000;

export const DEFAULT_MODEL_TIMEOUT_MS = 1_800_000;

export const LLM_TEST_TIMEOUT_MS = 5_000;

const MAX_CAPTURE_CHARS = 4 * 1024 * 1024;

const MAX_OUTPUT_CHARS = 16_000;

const MAX_ERROR_CHARS = 2_000;

const STATE_FILE_MODE = 0o600;

const STATE_DIR_MODE = 0o700;

const CONFIG_FILE_MODE = 0o600;

const ALLOWED_STATUSES: readonly LocalServerState["status"][] = [
    "stopped",
    "starting",
    "running",
    "restarting",
    "failed",
];

export type ProvisionOrganization = {
    name: string;
    slug?: string | null;
    departmentName?: string | null;
};

export type ProvisionLlm = {
    urlBase: string;
    model: string;
    apiKey?: string | null;
    keyEnv?: string | null;
};

export type ProvisionOptions = {
    paths: ServerPaths;
    pophBinary: string;
    platform?: NodeJS.Platform;
    port?: number | null;
    organization?: ProvisionOrganization | null;
    llm?: ProvisionLlm | null;
    defaultLocale?: string | null;
    skipModel?: boolean;
    parentEnv?: Readonly<Record<string, string | undefined>>;
    safeStorage?: SafeStorageAdapter | null;
    signal?: AbortSignal;
    onProgress?: (event: ProvisionProgress) => void;
    minFreeDiskBytes?: number;
    now?: () => string;
    commandTimeoutMs?: number;
    modelTimeoutMs?: number;
    freeDiskBytes?: (directory: string) => number;
    portProbe?: PortProbe;
};

export type ProvisionProgressStatus = "started" | "completed" | "skipped" | "failed";

export type ProvisionError = {
    code: string;
    message: string;
    step: ProvisionStepId;
};

export type ProvisionProgress = {
    step: ProvisionStepId;
    status: ProvisionProgressStatus;
    output: string;
    error: ProvisionError | null;
};

export type ProvisionStepOutcome = {
    step: ProvisionStepId;
    ok: boolean;
    skipped: boolean;
    cancelled: boolean;
    output: string;
    error: ProvisionError | null;
    state: LocalServerState;
};

export type ProvisionResult = {
    ok: boolean;
    cancelled: boolean;
    failedStep: ProvisionStepId | null;
    error: ProvisionError | null;
    steps: ProvisionStepOutcome[];
    state: LocalServerState;
    secretsBackend: SecretsBackend | null;
    fallbackNotice: boolean;
};

export type LlmConnectionErrorCode = "invalid_url" | "timeout" | "unreachable" | "http_error";

export type LlmConnectionResult =
    | { ok: true; status: number; modelCount: number | null }
    | { ok: false; code: LlmConnectionErrorCode; status?: number; message: string };

export type LlmConnectionOptions = {
    urlBase: string;
    apiKey?: string | null;
    timeoutMs?: number;
    fetch?: typeof fetch;
};

export type ConfigFacts = {
    port: number | null;
    tokenHash: string | null;
    tokenLabel: string | null;
};

type CommandRun = {
    stdout: string;
    stderr: string;
    exitCode: number | null;
    signal: NodeJS.Signals | null;
    timedOut: boolean;
    aborted: boolean;
    spawnErrorCode: string | null;
};

type RawCommandOutcome = {
    run: CommandRun;
    output: string;
};

type RawStepResult =
    | { ok: true; skipped: boolean; output: string }
    | { ok: false; cancelled: boolean; error: ProvisionError; output: string };

type StepContext = {
    options: ProvisionOptions;
    paths: ServerPaths;
    platform: NodeJS.Platform;
    parentEnv: Readonly<Record<string, string | undefined>>;
    now: () => string;
    commandTimeoutMs: number;
    modelTimeoutMs: number;
    minFreeDiskBytes: number;
    freeDiskBytes: (directory: string) => number;
    portProbe: PortProbe;
    state: LocalServerState;
};

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

function nonEmpty(value: string | null | undefined): string | null {
    if (typeof value !== "string") {
        return null;
    }
    const trimmed = value.trim();
    return trimmed === "" ? null : trimmed;
}

function truncateText(text: string, limit: number): string {
    if (text.length <= limit) {
        return text;
    }
    return text.slice(text.length - limit);
}

function canonicalSteps(steps: readonly ProvisionStepId[]): ProvisionStepId[] {
    return PROVISION_STEP_IDS.filter((step) => steps.includes(step));
}

export function readLocalServerState(statePath: string): LocalServerState {
    let parsed: unknown;
    try {
        parsed = JSON.parse(readFileSync(statePath, "utf8"));
    } catch {
        return emptyLocalServerState();
    }
    if (!isRecord(parsed)) {
        return emptyLocalServerState();
    }
    const statusValue = parsed["status"];
    const status = ALLOWED_STATUSES.includes(statusValue as LocalServerState["status"])
        ? (statusValue as LocalServerState["status"])
        : "stopped";
    const portValue = parsed["port"];
    const port = typeof portValue === "number" && Number.isInteger(portValue) && portValue > 0 ? portValue : null;
    const version = typeof parsed["version"] === "string" ? parsed["version"] : null;
    const lastError = typeof parsed["lastError"] === "string" ? parsed["lastError"] : null;
    const updatedAt = typeof parsed["updatedAt"] === "string" ? parsed["updatedAt"] : null;
    const rawSteps = Array.isArray(parsed["completedSteps"]) ? parsed["completedSteps"] : [];
    const completedSteps = canonicalSteps(
        rawSteps.filter((step): step is ProvisionStepId =>
            typeof step === "string" && PROVISION_STEP_IDS.includes(step as ProvisionStepId),
        ),
    );
    return { status, port, version, lastError, updatedAt, completedSteps };
}

function writeFileAtomic(path: string, content: string, mode: number): boolean {
    const temporary = `${path}.tmp-${process.pid}-${Date.now()}-${randomBytes(4).toString("hex")}`;
    try {
        mkdirSync(dirname(path), { recursive: true, mode: STATE_DIR_MODE });
        const fd = openSync(temporary, "wx", mode);
        try {
            writeFileSync(fd, content, "utf8");
            fsyncSync(fd);
        } finally {
            closeSync(fd);
        }
        chmodSync(temporary, mode);
        renameSync(temporary, path);
        chmodSync(path, mode);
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

export function writeLocalServerState(statePath: string, state: LocalServerState): void {
    const content = {
        status: ALLOWED_STATUSES.includes(state.status) ? state.status : "stopped",
        port: state.port,
        version: state.version,
        lastError: state.lastError,
        updatedAt: state.updatedAt,
        completedSteps: canonicalSteps(state.completedSteps),
    };
    if (!writeFileAtomic(statePath, `${JSON.stringify(content, null, 2)}\n`, STATE_FILE_MODE)) {
        throw new Error(`could not write state file: ${statePath}`);
    }
}

function unescapeTomlString(raw: string): string {
    try {
        return JSON.parse(`"${raw}"`) as string;
    } catch {
        return raw;
    }
}

export function parseConfigFacts(text: string): ConfigFacts {
    const portMatch = /^port\s*=\s*(\d+)\s*$/m.exec(text);
    const port = portMatch !== null && portMatch[1] !== undefined ? Number.parseInt(portMatch[1], 10) : null;
    const tokenMatch =
        /global_tokens\s*=\s*\[\s*\{\s*label\s*=\s*"((?:[^"\\]|\\.)*)"\s*,\s*hash\s*=\s*"((?:[^"\\]|\\.)*)"/.exec(
            text,
        );
    if (tokenMatch === null || tokenMatch[1] === undefined || tokenMatch[2] === undefined) {
        return { port, tokenHash: null, tokenLabel: null };
    }
    const label = unescapeTomlString(tokenMatch[1]);
    const hash = unescapeTomlString(tokenMatch[2]);
    return {
        port,
        tokenHash: hash === "" ? null : hash,
        tokenLabel: label === "" ? null : label,
    };
}

function readConfigFactsFromPath(configPath: string): ConfigFacts {
    try {
        return parseConfigFacts(readFileSync(configPath, "utf8"));
    } catch {
        return { port: null, tokenHash: null, tokenLabel: null };
    }
}

export function applyTokenHash(text: string, hash: string, label: string = DEFAULT_GLOBAL_TOKEN_LABEL): string {
    const lines = text.replace(/\r\n/g, "\n").split("\n");
    const kept: string[] = [];
    let skipping = false;
    for (const line of lines) {
        const trimmed = line.trim();
        if (trimmed.startsWith("[") && trimmed.endsWith("]")) {
            skipping = trimmed === "[admin]";
        }
        if (!skipping) {
            kept.push(line);
        }
    }
    while (kept.length > 0 && kept[kept.length - 1] === "") {
        kept.pop();
    }
    const block = [
        "[admin]",
        "global_tokens = [",
        `  { label = ${tomlString(label)}, hash = ${tomlString(hash)} },`,
        "]",
    ];
    return `${[...kept, "", ...block].join("\n")}\n`;
}

export function deriveOrganizationSlug(name: string): string {
    const lowered = name.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
    let slug = "";
    let lastHyphen = false;
    for (const character of lowered) {
        if ((character >= "a" && character <= "z") || (character >= "0" && character <= "9")) {
            slug += character;
            lastHyphen = false;
        } else if (!lastHyphen && slug !== "") {
            slug += "-";
            lastHyphen = true;
        }
    }
    while (slug.endsWith("-")) {
        slug = slug.slice(0, -1);
    }
    slug = slug.slice(0, 64);
    while (slug.endsWith("-")) {
        slug = slug.slice(0, -1);
    }
    return slug;
}

export function isValidOrganizationSlug(slug: string): boolean {
    return /^[a-z0-9-]{3,64}$/.test(slug);
}

export function defaultFreeDiskBytes(directory: string): number {
    const stats = statfsSync(directory);
    return stats.bavail * stats.bsize;
}

function isExecutableFile(path: string): boolean {
    try {
        const info = statSync(path);
        if (!info.isFile()) {
            return false;
        }
        accessSync(path, constants.X_OK);
        return true;
    } catch {
        return false;
    }
}

function ensureDirectories(paths: ServerPaths): void {
    mkdirSync(paths.serverDir, { recursive: true, mode: STATE_DIR_MODE });
    mkdirSync(paths.dataDir, { recursive: true, mode: STATE_DIR_MODE });
    mkdirSync(paths.logsDir, { recursive: true, mode: STATE_DIR_MODE });
}

function normalizedApiKey(options: ProvisionOptions): string | null {
    return nonEmpty(options.llm?.apiKey ?? null);
}

function keyEnvName(options: ProvisionOptions): string {
    return nonEmpty(options.llm?.keyEnv ?? null) ?? DEFAULT_LLM_KEY_ENV;
}

function defaultLocale(options: ProvisionOptions): string {
    return nonEmpty(options.defaultLocale ?? null) ?? "en-US";
}

function buildEnvFor(ctx: StepContext, record: SecretsRecord): Record<string, string> {
    const apiKey = normalizedApiKey(ctx.options);
    const llmValue = apiKey ?? record.llmKey;
    return buildChildEnv({
        parentEnv: ctx.parentEnv,
        platform: ctx.platform,
        secrets: {
            cipherKey: record.cipherKey,
            llmKey: llmValue !== null ? { envName: keyEnvName(ctx.options), value: llmValue } : null,
        },
    });
}

function secretValues(
    ctx: StepContext,
    record: SecretsRecord | null,
    extra: readonly (string | null | undefined)[] = [],
): (string | null | undefined)[] {
    return [
        record?.cipherKey,
        record?.llmKey,
        record?.adminToken,
        normalizedApiKey(ctx.options),
        ...extra,
    ];
}

function knownRecord(ctx: StepContext): SecretsRecord | null {
    const loaded = loadSecrets(ctx.paths.secretsPath, { safeStorage: ctx.options.safeStorage ?? null });
    return loaded.ok ? loaded.record : null;
}

function redactFor(
    ctx: StepContext,
    record: SecretsRecord | null,
    text: string,
    extra: readonly (string | null | undefined)[] = [],
): string {
    return redactSecrets(text, secretValues(ctx, record, extra));
}

function redactTokenJson(text: string): string {
    return text.replace(/((?:"[A-Za-z0-9_]+_token"\s*:\s*"))([^"]*)(")/g, "$1[hidden]$3");
}

function stepError(step: ProvisionStepId, code: string, message: string): ProvisionError {
    return { code, message: truncateText(message, MAX_ERROR_CHARS), step };
}

function failure(step: ProvisionStepId, code: string, message: string): RawStepResult {
    return { ok: false, cancelled: code === "cancelled", error: stepError(step, code, message), output: "" };
}

function failureWithOutput(
    step: ProvisionStepId,
    code: string,
    message: string,
    output: string,
): RawStepResult {
    const result: RawStepResult = {
        ok: false,
        cancelled: code === "cancelled",
        error: stepError(step, code, message),
        output: truncateText(output, MAX_OUTPUT_CHARS),
    };
    return result;
}

function runPoph(
    binary: string,
    args: readonly string[],
    options: {
        cwd: string;
        env: Record<string, string>;
        timeoutMs: number | null;
        signal?: AbortSignal;
    },
): Promise<CommandRun> {
    return new Promise((resolvePromise) => {
        if (options.signal?.aborted === true) {
            resolvePromise({
                stdout: "",
                stderr: "",
                exitCode: null,
                signal: null,
                timedOut: false,
                aborted: true,
                spawnErrorCode: null,
            });
            return;
        }
        let child: ChildProcess;
        try {
            child = spawn(binary, [...args], {
                cwd: options.cwd,
                env: options.env,
                stdio: ["ignore", "pipe", "pipe"],
                windowsHide: true,
            });
        } catch (error) {
            const code = isRecord(error) && typeof error["code"] === "string" ? error["code"] : "spawn_error";
            resolvePromise({
                stdout: "",
                stderr: "",
                exitCode: null,
                signal: null,
                timedOut: false,
                aborted: false,
                spawnErrorCode: code,
            });
            return;
        }
        let stdout = "";
        let stderr = "";
        let timedOut = false;
        let aborted = false;
        let settled = false;
        let timeout: NodeJS.Timeout | null = null;
        let killTimer: NodeJS.Timeout | null = null;
        const finish = (
            exitCode: number | null,
            signal: NodeJS.Signals | null,
            spawnErrorCode: string | null,
        ): void => {
            if (settled) {
                return;
            }
            settled = true;
            if (timeout !== null) {
                clearTimeout(timeout);
            }
            if (killTimer !== null) {
                clearTimeout(killTimer);
            }
            if (options.signal !== undefined) {
                options.signal.removeEventListener("abort", onAbort);
            }
            resolvePromise({ stdout, stderr, exitCode, signal, timedOut, aborted, spawnErrorCode });
        };
        const terminate = (): void => {
            try {
                child.kill("SIGTERM");
            } catch {
                void 0;
            }
            killTimer = setTimeout(() => {
                try {
                    child.kill("SIGKILL");
                } catch {
                    void 0;
                }
            }, 500);
            killTimer.unref();
        };
        const onAbort = (): void => {
            aborted = true;
            terminate();
        };
        if (options.signal !== undefined) {
            options.signal.addEventListener("abort", onAbort, { once: true });
        }
        if (options.timeoutMs !== null && options.timeoutMs > 0) {
            timeout = setTimeout(() => {
                timedOut = true;
                terminate();
            }, options.timeoutMs);
            timeout.unref();
        }
        child.stdout?.on("data", (chunk: Buffer | string) => {
            if (stdout.length < MAX_CAPTURE_CHARS) {
                stdout += chunk.toString();
            }
        });
        child.stderr?.on("data", (chunk: Buffer | string) => {
            if (stderr.length < MAX_CAPTURE_CHARS) {
                stderr += chunk.toString();
            }
        });
        child.once("error", (error: NodeJS.ErrnoException) => {
            finish(null, null, error.code ?? "spawn_error");
        });
        child.once("close", (code, signal) => {
            finish(code, signal, null);
        });
    });
}

function joinRunOutput(run: CommandRun): string {
    const parts = [run.stdout.trim(), run.stderr.trim()].filter((part) => part !== "");
    return parts.join("\n");
}

async function runRawCommand(
    ctx: StepContext,
    record: SecretsRecord,
    args: readonly string[],
    timeoutMs: number,
): Promise<RawCommandOutcome> {
    const env = buildEnvFor(ctx, record);
    const run = await runPoph(ctx.options.pophBinary, args, {
        cwd: ctx.paths.serverDir,
        env,
        timeoutMs,
        signal: ctx.options.signal,
    });
    return { run, output: redactFor(ctx, record, joinRunOutput(run)) };
}

function commandFailure(
    ctx: StepContext,
    record: SecretsRecord,
    step: ProvisionStepId,
    raw: RawCommandOutcome,
    label: string,
    extraSecrets: readonly (string | null | undefined)[] = [],
): RawStepResult {
    const run = raw.run;
    const output = redactFor(ctx, record, raw.output, extraSecrets);
    if (run.aborted) {
        return failureWithOutput(step, "cancelled", "provisioning cancelled", output);
    }
    if (run.spawnErrorCode !== null) {
        return failureWithOutput(step, "binary_unavailable", `could not start poph: ${run.spawnErrorCode}`, output);
    }
    if (run.timedOut) {
        return failureWithOutput(step, "timeout", `${label} timed out`, output);
    }
    if (run.exitCode !== 0) {
        return failureWithOutput(
            step,
            "command_failed",
            `${label} failed with exit code ${String(run.exitCode)}: ${output}`,
            output,
        );
    }
    return failureWithOutput(step, "command_failed", `${label} failed: ${output}`, output);
}

function parseJsonObject(text: string): Record<string, unknown> | null {
    try {
        const parsed: unknown = JSON.parse(text.trim());
        return isRecord(parsed) ? parsed : null;
    } catch {
        return null;
    }
}

type JsonCommandOutcome =
    | { ok: true; parsed: Record<string, unknown>; output: string }
    | { ok: false; result: RawStepResult };

async function runJsonCommand(
    ctx: StepContext,
    record: SecretsRecord,
    step: ProvisionStepId,
    args: readonly string[],
    timeoutMs: number,
    label: string,
): Promise<JsonCommandOutcome> {
    const raw = await runRawCommand(ctx, record, args, timeoutMs);
    const run = raw.run;
    if (run.aborted || run.spawnErrorCode !== null || run.timedOut || run.exitCode !== 0) {
        return { ok: false, result: commandFailure(ctx, record, step, raw, label) };
    }
    const parsed = parseJsonObject(run.stdout);
    if (parsed === null || parsed["report_version"] !== 1) {
        return {
            ok: false,
            result: failureWithOutput(
                step,
                "invalid_output",
                `${label} did not answer the expected JSON report`,
                raw.output,
            ),
        };
    }
    return { ok: true, parsed, output: raw.output };
}

function ensureSecretsForStep(
    ctx: StepContext,
    step: ProvisionStepId,
): { ok: true; record: SecretsRecord } | { ok: false; result: RawStepResult } {
    const ensured = ensureSecrets(ctx.paths.secretsPath, {
        safeStorage: ctx.options.safeStorage ?? null,
        defaultLlmKey: normalizedApiKey(ctx.options),
    });
    if (!ensured.ok) {
        const secretsError: SecretsFailure = ensured;
        return {
            ok: false,
            result: failure(step, secretsError.code, secretsError.message),
        };
    }
    return { ok: true, record: ensured.record };
}

function parsePophVersion(output: string): string | null {
    const match = /(\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?)/.exec(output);
    return match !== null && match[1] !== undefined ? match[1] : null;
}

async function runCheck(ctx: StepContext): Promise<RawStepResult> {
    const step: ProvisionStepId = "check";
    try {
        ensureDirectories(ctx.paths);
    } catch {
        return failure(step, "write_failed", "could not prepare the server folders");
    }
    const secrets = ensureSecretsForStep(ctx, step);
    if (!secrets.ok) {
        return secrets.result;
    }
    const record = secrets.record;
    if (!isExecutableFile(ctx.options.pophBinary)) {
        return failure(step, "binary_unavailable", `poph binary is not executable: ${ctx.options.pophBinary}`);
    }
    const env = buildEnvFor(ctx, record);
    const versionArgs = ["--config", ctx.paths.configPath, "--version"];
    const versionRun = await runPoph(ctx.options.pophBinary, versionArgs, {
        cwd: ctx.paths.serverDir,
        env,
        timeoutMs: ctx.commandTimeoutMs,
        signal: ctx.options.signal,
    });
    const versionRaw: RawCommandOutcome = {
        run: versionRun,
        output: redactFor(ctx, record, joinRunOutput(versionRun)),
    };
    if (versionRun.aborted || versionRun.spawnErrorCode !== null || versionRun.timedOut || versionRun.exitCode !== 0) {
        return commandFailure(ctx, record, step, versionRaw, "poph --version");
    }
    const version = parsePophVersion(versionRun.stdout);
    if (version === null) {
        return failureWithOutput(step, "invalid_output", "poph --version did not report a version", versionRaw.output);
    }
    ctx.state.version = version;
    const outputs: string[] = [versionRaw.output];
    if (existsSync(ctx.paths.configPath)) {
        const doctorRun = await runPoph(
            ctx.options.pophBinary,
            ["--config", ctx.paths.configPath, "doctor", "--json"],
            {
                cwd: ctx.paths.serverDir,
                env,
                timeoutMs: ctx.commandTimeoutMs,
                signal: ctx.options.signal,
            },
        );
        const doctorRaw: RawCommandOutcome = {
            run: doctorRun,
            output: redactFor(ctx, record, joinRunOutput(doctorRun)),
        };
        if (doctorRun.aborted || doctorRun.spawnErrorCode !== null || doctorRun.timedOut) {
            return commandFailure(ctx, record, step, doctorRaw, "poph doctor");
        }
        const parsed = parseJsonObject(doctorRun.stdout);
        if (parsed === null || parsed["report_version"] !== 1) {
            return failureWithOutput(
                step,
                "invalid_output",
                "poph doctor did not answer the expected JSON report",
                doctorRaw.output,
            );
        }
        outputs.push(doctorRaw.output);
    }
    let freeBytes: number;
    try {
        freeBytes = ctx.freeDiskBytes(ctx.paths.serverDir);
    } catch {
        return failure(step, "disk_check_failed", "could not read the free disk space");
    }
    if (!Number.isFinite(freeBytes) || freeBytes < ctx.minFreeDiskBytes) {
        return failure(
            step,
            "insufficient_disk",
            `at least ${ctx.minFreeDiskBytes} bytes of free disk space are required`,
        );
    }
    const probePath = join(
        ctx.paths.serverDir,
        `.write-probe-${process.pid}-${randomBytes(6).toString("hex")}`,
    );
    try {
        writeFileSync(probePath, "ok", { mode: 0o600, flag: "wx" });
    } catch {
        return failure(step, "data_folder_unwritable", "the server folder is not writable");
    } finally {
        try {
            unlinkSync(probePath);
        } catch {
            void 0;
        }
    }
    const facts = readConfigFactsFromPath(ctx.paths.configPath);
    const preferred = ctx.options.port ?? ctx.state.port ?? facts.port ?? null;
    const selection = await choosePort({ preferredPort: preferred, isPortFree: ctx.portProbe });
    if (!selection.ok) {
        return failure(step, "no_free_port", selection.message);
    }
    ctx.state.port = selection.port;
    outputs.push(`port = ${selection.port}`);
    return { ok: true, skipped: false, output: truncateText(outputs.join("\n"), MAX_OUTPUT_CHARS) };
}

async function runConfig(ctx: StepContext): Promise<RawStepResult> {
    const step: ProvisionStepId = "config";
    try {
        ensureDirectories(ctx.paths);
    } catch {
        return failure(step, "write_failed", "could not prepare the server folders");
    }
    const secrets = ensureSecretsForStep(ctx, step);
    if (!secrets.ok) {
        return secrets.result;
    }
    let record = secrets.record;
    const apiKey = normalizedApiKey(ctx.options);
    if (apiKey !== null && record.llmKey !== apiKey) {
        const updated = updateSecrets(
            ctx.paths.secretsPath,
            { llmKey: apiKey },
            { safeStorage: ctx.options.safeStorage ?? null },
        );
        if (!updated.ok) {
            return failure(step, updated.code, updated.message);
        }
        record = updated.record;
    }
    const facts = readConfigFactsFromPath(ctx.paths.configPath);
    const preferred = ctx.state.port ?? ctx.options.port ?? facts.port ?? null;
    const selection = await choosePort({ preferredPort: preferred, isPortFree: ctx.portProbe });
    if (!selection.ok) {
        return failure(step, "no_free_port", selection.message);
    }
    ctx.state.port = selection.port;
    const llmInput =
        ctx.options.llm === null || ctx.options.llm === undefined
            ? null
            : {
                  urlBase: ctx.options.llm.urlBase,
                  model: ctx.options.llm.model,
                  keyEnv: keyEnvName(ctx.options),
              };
    const rendered = renderPophToml({
        port: selection.port,
        dataDirectory: ctx.paths.dataDir,
        defaultLocale: defaultLocale(ctx.options),
        llm: llmInput,
        globalTokenHash: facts.tokenHash,
        globalTokenLabel: facts.tokenLabel ?? DEFAULT_GLOBAL_TOKEN_LABEL,
    });
    if (!writeFileAtomic(ctx.paths.configPath, rendered, CONFIG_FILE_MODE)) {
        return failure(step, "write_failed", `could not write ${ctx.paths.configPath}`);
    }
    if (ctx.options.signal?.aborted === true) {
        return failure(step, "cancelled", "provisioning cancelled");
    }
    return {
        ok: true,
        skipped: false,
        output: redactFor(ctx, record, `poph.toml written with port ${selection.port}`),
    };
}

async function runMigrate(ctx: StepContext): Promise<RawStepResult> {
    const step: ProvisionStepId = "migrate";
    if (!existsSync(ctx.paths.configPath)) {
        return failure(step, "missing_config", "run the config step first");
    }
    const secrets = ensureSecretsForStep(ctx, step);
    if (!secrets.ok) {
        return secrets.result;
    }
    const result = await runJsonCommand(
        ctx,
        secrets.record,
        step,
        ["--config", ctx.paths.configPath, "migrate", "--json"],
        ctx.commandTimeoutMs,
        "poph migrate",
    );
    if (!result.ok) {
        return result.result;
    }
    return { ok: true, skipped: false, output: result.output };
}

async function runModel(ctx: StepContext): Promise<RawStepResult> {
    const step: ProvisionStepId = "model";
    if (ctx.options.skipModel === true) {
        return { ok: true, skipped: true, output: "search model installation skipped by choice" };
    }
    if (!existsSync(ctx.paths.configPath)) {
        return failure(step, "missing_config", "run the config step first");
    }
    const secrets = ensureSecretsForStep(ctx, step);
    if (!secrets.ok) {
        return secrets.result;
    }
    const result = await runJsonCommand(
        ctx,
        secrets.record,
        step,
        ["--config", ctx.paths.configPath, "model", "install", "--json"],
        ctx.modelTimeoutMs,
        "poph model install",
    );
    if (!result.ok) {
        return result.result;
    }
    return { ok: true, skipped: false, output: result.output };
}

function extractTokenValue(parsed: Record<string, unknown>): string | null {
    const direct = parsed["token_value"];
    if (typeof direct === "string" && direct !== "") {
        return direct;
    }
    for (const key of Object.keys(parsed)) {
        if (key.endsWith("_token")) {
            const value = parsed[key];
            if (typeof value === "string" && value !== "") {
                return value;
            }
        }
    }
    return null;
}

async function runToken(ctx: StepContext): Promise<RawStepResult> {
    const step: ProvisionStepId = "token";
    if (!existsSync(ctx.paths.configPath)) {
        return failure(step, "missing_config", "run the config step first");
    }
    const secrets = ensureSecretsForStep(ctx, step);
    if (!secrets.ok) {
        return secrets.result;
    }
    let record = secrets.record;
    const facts = readConfigFactsFromPath(ctx.paths.configPath);
    if (facts.tokenHash !== null && record.adminToken !== null) {
        return {
            ok: true,
            skipped: true,
            output: redactFor(ctx, record, "existing token hash found; token step skipped"),
        };
    }
    const raw = await runRawCommand(
        ctx,
        record,
        ["--config", ctx.paths.configPath, "token", "global", "--label", DEFAULT_GLOBAL_TOKEN_LABEL, "--json"],
        ctx.commandTimeoutMs,
    );
    const run = raw.run;
    if (run.aborted || run.spawnErrorCode !== null || run.timedOut || run.exitCode !== 0) {
        const redacted = redactTokenJson(redactFor(ctx, record, raw.output));
        const failedRaw: RawCommandOutcome = { run, output: redacted };
        return commandFailure(ctx, record, step, failedRaw, "poph token global");
    }
    const parsed = parseJsonObject(run.stdout);
    if (parsed === null || parsed["report_version"] !== 1) {
        return failureWithOutput(
            step,
            "invalid_output",
            "poph token global did not answer the expected JSON report",
            redactTokenJson(raw.output),
        );
    }
    const tokenValue = extractTokenValue(parsed);
    const hashValue = parsed["hash"];
    const hash = typeof hashValue === "string" && hashValue !== "" ? hashValue : null;
    if (tokenValue === null || hash === null) {
        return failureWithOutput(
            step,
            "invalid_output",
            "poph token global did not return the token value and hash",
            redactTokenJson(raw.output),
        );
    }
    const output = redactFor(ctx, record, redactTokenJson(raw.output), [tokenValue]);
    const updated = updateSecrets(
        ctx.paths.secretsPath,
        { adminToken: tokenValue },
        { safeStorage: ctx.options.safeStorage ?? null },
    );
    if (!updated.ok) {
        return failureWithOutput(step, updated.code, updated.message, output);
    }
    record = updated.record;
    let currentText: string;
    try {
        currentText = readFileSync(ctx.paths.configPath, "utf8");
    } catch {
        return failureWithOutput(step, "missing_config", "could not read poph.toml", output);
    }
    const nextText = applyTokenHash(currentText, hash, DEFAULT_GLOBAL_TOKEN_LABEL);
    if (!writeFileAtomic(ctx.paths.configPath, nextText, CONFIG_FILE_MODE)) {
        return failureWithOutput(step, "write_failed", "could not write poph.toml", output);
    }
    return { ok: true, skipped: false, output: redactFor(ctx, record, output, [tokenValue]) };
}

async function runOrganization(ctx: StepContext): Promise<RawStepResult> {
    const step: ProvisionStepId = "organization";
    if (!existsSync(ctx.paths.configPath)) {
        return failure(step, "missing_config", "run the config step first");
    }
    const organization = ctx.options.organization;
    if (organization === null || organization === undefined) {
        return failure(step, "invalid_organization", "organization settings are required");
    }
    const name = organization.name.trim();
    if (name === "") {
        return failure(step, "invalid_organization", "organization name is required");
    }
    const slugInput = nonEmpty(organization.slug ?? null);
    const slug = slugInput ?? deriveOrganizationSlug(name);
    if (!isValidOrganizationSlug(slug)) {
        return failure(step, "invalid_organization", "invalid organization slug");
    }
    const departmentName = nonEmpty(organization.departmentName ?? null) ?? "Support";
    const secrets = ensureSecretsForStep(ctx, step);
    if (!secrets.ok) {
        return secrets.result;
    }
    const record = secrets.record;
    const outputs: string[] = [];
    const showArgs = ["--config", ctx.paths.configPath, "--offline", "org", "show", slug, "--json"];
    const showRaw = await runRawCommand(ctx, record, showArgs, ctx.commandTimeoutMs);
    if (showRaw.run.aborted) {
        return commandFailure(ctx, record, step, showRaw, "poph org show");
    }
    if (showRaw.run.spawnErrorCode !== null || showRaw.run.timedOut) {
        return commandFailure(ctx, record, step, showRaw, "poph org show");
    }
    let orgExists = false;
    if (showRaw.run.exitCode === 0) {
        const parsed = parseJsonObject(showRaw.run.stdout);
        if (parsed === null || parsed["report_version"] !== 1) {
            return failureWithOutput(
                step,
                "invalid_output",
                "poph org show did not answer the expected JSON report",
                showRaw.output,
            );
        }
        orgExists = true;
        outputs.push(showRaw.output);
    }
    if (!orgExists) {
        const createRaw = await runRawCommand(
            ctx,
            record,
            [
                "--config",
                ctx.paths.configPath,
                "--offline",
                "org",
                "create",
                "--name",
                name,
                "--slug",
                slug,
                "--json",
            ],
            ctx.commandTimeoutMs,
        );
        if (
            createRaw.run.aborted ||
            createRaw.run.spawnErrorCode !== null ||
            createRaw.run.timedOut ||
            createRaw.run.exitCode !== 0
        ) {
            const recheck = await runRawCommand(ctx, record, showArgs, ctx.commandTimeoutMs);
            if (recheck.run.exitCode === 0 && recheck.run.spawnErrorCode === null && !recheck.run.timedOut) {
                orgExists = true;
                outputs.push(recheck.output);
            } else {
                return commandFailure(ctx, record, step, createRaw, "poph org create");
            }
        } else {
            const parsed = parseJsonObject(createRaw.run.stdout);
            if (parsed === null || parsed["report_version"] !== 1) {
                return failureWithOutput(
                    step,
                    "invalid_output",
                    "poph org create did not answer the expected JSON report",
                    createRaw.output,
                );
            }
            outputs.push(createRaw.output);
        }
    }
    const listArgs = ["--config", ctx.paths.configPath, "--offline", "--org", slug, "department", "list", "--json"];
    const listRaw = await runRawCommand(ctx, record, listArgs, ctx.commandTimeoutMs);
    if (
        listRaw.run.aborted ||
        listRaw.run.spawnErrorCode !== null ||
        listRaw.run.timedOut ||
        listRaw.run.exitCode !== 0
    ) {
        return commandFailure(ctx, record, step, listRaw, "poph department list");
    }
    const listParsed = parseJsonObject(listRaw.run.stdout);
    if (
        listParsed === null ||
        listParsed["report_version"] !== 1 ||
        !Array.isArray(listParsed["departments"])
    ) {
        return failureWithOutput(
            step,
            "invalid_output",
            "poph department list did not answer the expected JSON report",
            listRaw.output,
        );
    }
    const departments = listParsed["departments"];
    let departmentExists = departments.some(
        (item) => isRecord(item) && typeof item["name"] === "string" && item["name"].toLowerCase() === departmentName.toLowerCase(),
    );
    if (!departmentExists) {
        const createDeptRaw = await runRawCommand(
            ctx,
            record,
            [
                "--config",
                ctx.paths.configPath,
                "--offline",
                "--org",
                slug,
                "department",
                "create",
                "--name",
                departmentName,
                "--json",
            ],
            ctx.commandTimeoutMs,
        );
        if (
            createDeptRaw.run.aborted ||
            createDeptRaw.run.spawnErrorCode !== null ||
            createDeptRaw.run.timedOut ||
            createDeptRaw.run.exitCode !== 0
        ) {
            const relist = await runRawCommand(ctx, record, listArgs, ctx.commandTimeoutMs);
            const relistParsed = parseJsonObject(relist.run.stdout);
            if (
                relist.run.exitCode === 0 &&
                relistParsed !== null &&
                Array.isArray(relistParsed["departments"]) &&
                relistParsed["departments"].some(
                    (item) =>
                        isRecord(item) &&
                        typeof item["name"] === "string" &&
                        item["name"].toLowerCase() === departmentName.toLowerCase(),
                )
            ) {
                departmentExists = true;
                outputs.push(relist.output);
            } else {
                return commandFailure(ctx, record, step, createDeptRaw, "poph department create");
            }
        } else {
            const parsed = parseJsonObject(createDeptRaw.run.stdout);
            if (parsed === null || parsed["report_version"] !== 1) {
                return failureWithOutput(
                    step,
                    "invalid_output",
                    "poph department create did not answer the expected JSON report",
                    createDeptRaw.output,
                );
            }
            outputs.push(createDeptRaw.output);
        }
    }
    const skipped = orgExists && departmentExists;
    return {
        ok: true,
        skipped,
        output: truncateText(
            redactFor(ctx, record, outputs.join("\n") || "organization already exists"),
            MAX_OUTPUT_CHARS,
        ),
    };
}

function stepRunner(step: ProvisionStepId): (ctx: StepContext) => Promise<RawStepResult> {
    switch (step) {
        case "check":
            return runCheck;
        case "config":
            return runConfig;
        case "migrate":
            return runMigrate;
        case "model":
            return runModel;
        case "token":
            return runToken;
        case "organization":
            return runOrganization;
    }
}

function buildContext(options: ProvisionOptions): StepContext {
    const paths = options.paths;
    const portProbe: PortProbe = options.portProbe ?? ((port: number) => isPortFree(port));
    return {
        options,
        paths,
        platform: options.platform ?? process.platform,
        parentEnv: options.parentEnv ?? process.env,
        now: options.now ?? (() => new Date().toISOString()),
        commandTimeoutMs: options.commandTimeoutMs ?? DEFAULT_COMMAND_TIMEOUT_MS,
        modelTimeoutMs: options.modelTimeoutMs ?? DEFAULT_MODEL_TIMEOUT_MS,
        minFreeDiskBytes: options.minFreeDiskBytes ?? DEFAULT_MIN_FREE_DISK_BYTES,
        freeDiskBytes: options.freeDiskBytes ?? defaultFreeDiskBytes,
        portProbe,
        state: readLocalServerState(paths.statePath),
    };
}

function emitProgress(ctx: StepContext, event: ProvisionProgress): void {
    const handler = ctx.options.onProgress;
    if (handler === undefined) {
        return;
    }
    try {
        handler(event);
    } catch {
        void 0;
    }
}

function persistState(ctx: StepContext): boolean {
    try {
        writeLocalServerState(ctx.paths.statePath, ctx.state);
        return true;
    } catch {
        return false;
    }
}

async function executeStep(ctx: StepContext, step: ProvisionStepId): Promise<ProvisionStepOutcome> {
    if (ctx.options.signal?.aborted === true) {
        const error = stepError(step, "cancelled", "provisioning cancelled");
        ctx.state.lastError = null;
        ctx.state.updatedAt = ctx.now();
        persistState(ctx);
        emitProgress(ctx, { step, status: "failed", output: "", error });
        return {
            step,
            ok: false,
            skipped: false,
            cancelled: true,
            output: "",
            error,
            state: { ...ctx.state, completedSteps: [...ctx.state.completedSteps] },
        };
    }
    emitProgress(ctx, { step, status: "started", output: "", error: null });
    let raw: RawStepResult;
    try {
        raw = await stepRunner(step)(ctx);
    } catch (error) {
        const message = error instanceof Error ? error.message : String(error);
        const redacted = redactFor(ctx, knownRecord(ctx), message);
        raw = { ok: false, cancelled: false, error: stepError(step, "unexpected_error", redacted), output: "" };
    }
    if (raw.ok) {
        if (!ctx.state.completedSteps.includes(step)) {
            ctx.state.completedSteps = canonicalSteps([...ctx.state.completedSteps, step]);
        }
        ctx.state.lastError = null;
        ctx.state.updatedAt = ctx.now();
        if (!persistState(ctx)) {
            const error = stepError(step, "state_write_failed", "could not persist provisioning state");
            emitProgress(ctx, { step, status: "failed", output: raw.output, error });
            return {
                step,
                ok: false,
                skipped: false,
                cancelled: false,
                output: raw.output,
                error,
                state: { ...ctx.state, completedSteps: [...ctx.state.completedSteps] },
            };
        }
        const status: ProvisionProgressStatus = raw.skipped ? "skipped" : "completed";
        emitProgress(ctx, { step, status, output: raw.output, error: null });
        return {
            step,
            ok: true,
            skipped: raw.skipped,
            cancelled: false,
            output: raw.output,
            error: null,
            state: { ...ctx.state, completedSteps: [...ctx.state.completedSteps] },
        };
    }
    if (raw.cancelled) {
        ctx.state.lastError = null;
    } else {
        ctx.state.lastError = raw.error.message;
    }
    ctx.state.updatedAt = ctx.now();
    persistState(ctx);
    emitProgress(ctx, { step, status: "failed", output: raw.output, error: raw.error });
    return {
        step,
        ok: false,
        skipped: false,
        cancelled: raw.cancelled,
        output: raw.output,
        error: raw.error,
        state: { ...ctx.state, completedSteps: [...ctx.state.completedSteps] },
    };
}

function isSatisfied(ctx: StepContext, step: ProvisionStepId): boolean {
    if (!ctx.state.completedSteps.includes(step)) {
        return false;
    }
    const facts = readConfigFactsFromPath(ctx.paths.configPath);
    if (step === "check") {
        return ctx.state.port !== null && isAllowedPort(ctx.state.port);
    }
    if (step === "config") {
        if (!existsSync(ctx.paths.configPath) || !existsSync(ctx.paths.secretsPath)) {
            return false;
        }
        if (facts.port === null) {
            return false;
        }
        if (ctx.state.port === null) {
            ctx.state.port = facts.port;
        }
        if (facts.port !== ctx.state.port) {
            return false;
        }
        const loaded = loadSecrets(ctx.paths.secretsPath, { safeStorage: ctx.options.safeStorage ?? null });
        return loaded.ok;
    }
    if (step === "token") {
        if (facts.tokenHash === null) {
            return false;
        }
        const loaded = loadSecrets(ctx.paths.secretsPath, { safeStorage: ctx.options.safeStorage ?? null });
        return loaded.ok && loaded.record.adminToken !== null;
    }
    return true;
}

function secretsStatus(ctx: StepContext): { backend: SecretsBackend | null; fallbackNotice: boolean } {
    const loaded = loadSecrets(ctx.paths.secretsPath, { safeStorage: ctx.options.safeStorage ?? null });
    if (!loaded.ok) {
        return { backend: null, fallbackNotice: false };
    }
    return { backend: loaded.backend, fallbackNotice: loaded.fallbackNotice };
}

function copyState(state: LocalServerState): LocalServerState {
    return { ...state, completedSteps: [...state.completedSteps] };
}

export async function runProvisionStep(step: ProvisionStepId, options: ProvisionOptions): Promise<ProvisionStepOutcome> {
    const ctx = buildContext(options);
    return executeStep(ctx, step);
}

export async function provisionLocalServer(options: ProvisionOptions): Promise<ProvisionResult> {
    const ctx = buildContext(options);
    const steps: ProvisionStepOutcome[] = [];
    for (const step of PROVISION_STEP_IDS) {
        if (ctx.options.signal?.aborted === true) {
            const error = stepError(step, "cancelled", "provisioning cancelled");
            const status = secretsStatus(ctx);
            return {
                ok: false,
                cancelled: true,
                failedStep: null,
                error,
                steps,
                state: copyState(ctx.state),
                secretsBackend: status.backend,
                fallbackNotice: status.fallbackNotice,
            };
        }
        if (isSatisfied(ctx, step)) {
            emitProgress(ctx, { step, status: "skipped", output: "", error: null });
            steps.push({
                step,
                ok: true,
                skipped: true,
                cancelled: false,
                output: "",
                error: null,
                state: copyState(ctx.state),
            });
            continue;
        }
        const outcome = await executeStep(ctx, step);
        steps.push(outcome);
        if (!outcome.ok) {
            const status = secretsStatus(ctx);
            return {
                ok: false,
                cancelled: outcome.cancelled,
                failedStep: step,
                error: outcome.error,
                steps,
                state: copyState(ctx.state),
                secretsBackend: status.backend,
                fallbackNotice: status.fallbackNotice,
            };
        }
    }
    const status = secretsStatus(ctx);
    return {
        ok: true,
        cancelled: false,
        failedStep: null,
        error: null,
        steps,
        state: copyState(ctx.state),
        secretsBackend: status.backend,
        fallbackNotice: status.fallbackNotice,
    };
}

function invalidConnectionUrl(message: string): LlmConnectionResult {
    return { ok: false, code: "invalid_url", message };
}

export async function testLlmConnection(options: LlmConnectionOptions): Promise<LlmConnectionResult> {
    const urlBase = typeof options.urlBase === "string" ? options.urlBase.trim().replace(/\/+$/, "") : "";
    if (urlBase === "") {
        return invalidConnectionUrl("the provider address is empty");
    }
    let parsed: URL;
    try {
        parsed = new URL(urlBase);
    } catch {
        return invalidConnectionUrl("the provider address is not a valid URL");
    }
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
        return invalidConnectionUrl("the provider address must use http or https");
    }
    if (parsed.username !== "" || parsed.password !== "") {
        return invalidConnectionUrl("the provider address must not contain credentials");
    }
    const apiKey = nonEmpty(options.apiKey ?? null);
    const timeoutMs =
        typeof options.timeoutMs === "number" && Number.isFinite(options.timeoutMs) && options.timeoutMs > 0
            ? options.timeoutMs
            : LLM_TEST_TIMEOUT_MS;
    const fetchFn = options.fetch ?? globalThis.fetch;
    const headers: Record<string, string> = { Accept: "application/json" };
    if (apiKey !== null) {
        headers["Authorization"] = `Bearer ${apiKey}`;
    }
    const controller = new AbortController();
    let timer: NodeJS.Timeout | null = null;
    let timedOut = false;
    const timeoutPromise = new Promise<"timeout">((resolvePromise) => {
        timer = setTimeout(() => {
            timedOut = true;
            controller.abort();
            resolvePromise("timeout");
        }, timeoutMs);
        timer.unref();
    });
    let response: Response;
    try {
        const requestPromise = fetchFn(`${urlBase}/models`, {
            method: "GET",
            headers,
            signal: controller.signal,
        });
        const raced = await Promise.race([requestPromise, timeoutPromise]);
        if (raced === "timeout") {
            void requestPromise.catch(() => undefined);
            return { ok: false, code: "timeout", message: `connection test timed out after ${timeoutMs} ms` };
        }
        response = raced;
    } catch (error) {
        if (timedOut) {
            return { ok: false, code: "timeout", message: `connection test timed out after ${timeoutMs} ms` };
        }
        const rawMessage = error instanceof Error ? error.message : String(error);
        const message = redactSecrets(rawMessage, [apiKey]);
        return { ok: false, code: "unreachable", message: `could not reach the provider: ${message}` };
    } finally {
        if (timer !== null) {
            clearTimeout(timer);
        }
    }
    if (response.status < 200 || response.status >= 300) {
        return {
            ok: false,
            code: "http_error",
            status: response.status,
            message: `provider answered HTTP ${response.status}`,
        };
    }
    let modelCount: number | null = null;
    try {
        const text = await response.text();
        const parsedBody: unknown = JSON.parse(text);
        if (isRecord(parsedBody) && Array.isArray(parsedBody["data"])) {
            modelCount = parsedBody["data"].length;
        }
    } catch {
        modelCount = null;
    }
    return { ok: true, status: response.status, modelCount };
}
