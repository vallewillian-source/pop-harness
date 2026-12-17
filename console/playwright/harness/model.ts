import { execFile } from "node:child_process";
import { accessSync, constants, existsSync, mkdtempSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import { assertNotLocalStackPath, assertTmpdirAllowed } from "./guards";

export const MODEL_FILES: readonly string[] = ["model_int8.onnx", "tokenizer.json"];

const INSTALL_TIMEOUT_MS = 1800_000;
const OUTPUT_LIMIT_BYTES = 10 * 1024 * 1024;

export function modelCacheDir(): string {
    const override = (process.env.POPH_E2E_MODELS_DIR ?? "").trim();
    const dir =
        override === ""
            ? join(homedir(), ".cache", "pop-harness-console-e2e", "models")
            : resolve(override);
    assertNotLocalStackPath(dir, "models directory");
    return dir;
}

export function modelReady(dir: string = modelCacheDir()): boolean {
    assertNotLocalStackPath(dir, "models directory");
    for (const file of MODEL_FILES) {
        const path = join(dir, file);
        if (!existsSync(path)) {
            return false;
        }
        const stat = statSync(path);
        if (!stat.isFile() || stat.size <= 0) {
            return false;
        }
    }
    return true;
}

function sanitizedEnvironment(): Record<string, string> {
    const env: Record<string, string> = {};
    for (const name of ["PATH", "HOME"]) {
        const value = process.env[name];
        if (value !== undefined && value.trim() !== "") {
            env[name] = value;
        }
    }
    return env;
}

function runFile(
    binary: string,
    args: string[],
): Promise<{ stdout: string; stderr: string }> {
    return new Promise((resolvePromise, rejectPromise) => {
        execFile(
            binary,
            args,
            {
                env: sanitizedEnvironment(),
                timeout: INSTALL_TIMEOUT_MS,
                maxBuffer: OUTPUT_LIMIT_BYTES,
            },
            (error, stdout, stderr) => {
                if (error) {
                    const tail = `${stdout}\n${stderr}`.trim().slice(-4000);
                    rejectPromise(new Error(`model install failed: ${tail === "" ? error.message : tail}`));
                    return;
                }
                resolvePromise({ stdout, stderr });
            },
        );
    });
}

export async function installModel(
    binary: string,
    modelsDir: string = modelCacheDir(),
): Promise<string> {
    const resolvedBinary = resolve(binary);
    const resolvedModels = resolve(modelsDir);
    assertNotLocalStackPath(resolvedBinary, "binary");
    assertNotLocalStackPath(resolvedModels, "models directory");
    if (!existsSync(resolvedBinary)) {
        throw new Error(`poph binary not found: ${resolvedBinary}`);
    }
    accessSync(resolvedBinary, constants.X_OK);
    const tmpRoot = assertTmpdirAllowed();
    const workDir = mkdtempSync(join(tmpRoot, "poph-e2e-model-"));
    try {
        const configPath = join(workDir, "poph.toml");
        const toml = [
            "[data]",
            `directory = ${JSON.stringify(join(workDir, "data"))}`,
            `models = ${JSON.stringify(resolvedModels)}`,
            "",
        ].join("\n");
        writeFileSync(configPath, toml, { mode: 0o600 });
        await runFile(resolvedBinary, ["--config", configPath, "model", "install", "--json"]);
    } finally {
        rmSync(workDir, { recursive: true, force: true });
    }
    if (!modelReady(resolvedModels)) {
        throw new Error(`model files are missing after install in ${resolvedModels}`);
    }
    return resolvedModels;
}
