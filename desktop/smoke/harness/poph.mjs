import { execFileSync, spawn, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import {
    appendFileSync,
    chmodSync,
    closeSync,
    existsSync,
    mkdirSync,
    openSync,
    readFileSync,
    realpathSync,
    renameSync,
    statSync,
    writeFileSync,
} from "node:fs";
import { createServer } from "node:net";
import { homedir } from "node:os";
import { basename, dirname, join, resolve, sep } from "node:path";

const STATE_SCHEMA = 1;
const FORBIDDEN_PORTS = new Set([
    8098, 8110, 18491, 18493, 18495, 18496, 18795, 18796, 18797, 5232, 8081, 8045, 9000, 9001, 5432,
    6379,
]);
const HEALTH_TIMEOUT_MS = 25_000;
const HEALTH_POLL_MS = 150;
const STOP_TIMEOUT_MS = 6_000;
const LOG_TAIL_CHARS = 4000;
const PORT_ATTEMPTS = 20;

function localStackRoots() {
    const home = homedir();
    return [join(home, ".cache", "poph-local-stack"), join(home, ".config", "poph-local-stack")];
}

function canonicalPath(path) {
    let absolute = resolve(path);
    const tail = [];
    while (!existsSync(absolute)) {
        const parent = dirname(absolute);
        if (parent === absolute) {
            break;
        }
        tail.unshift(basename(absolute));
        absolute = parent;
    }
    let real = absolute;
    try {
        real = realpathSync(absolute);
    } catch {
        real = absolute;
    }
    return tail.length === 0 ? real : join(real, ...tail);
}

function assertNotLocalStackPath(path, label) {
    const candidate = canonicalPath(path);
    for (const root of localStackRoots()) {
        const canonicalRoot = canonicalPath(root);
        if (candidate === canonicalRoot || candidate.startsWith(`${canonicalRoot}${sep}`)) {
            throw new Error(`refusing ${label} under the local stack directory: ${path}`);
        }
    }
}

function isAllowedPort(port) {
    return Number.isInteger(port) && port >= 1024 && port <= 65535 && !FORBIDDEN_PORTS.has(port);
}

function bindEphemeralPort() {
    return new Promise((resolvePromise, rejectPromise) => {
        const server = createServer();
        server.once("error", rejectPromise);
        server.listen(0, "127.0.0.1", () => {
            const address = server.address();
            if (address === null || typeof address === "string") {
                server.close(() => rejectPromise(new Error("could not read the ephemeral port")));
                return;
            }
            const port = address.port;
            server.close((error) => {
                if (error) {
                    rejectPromise(error);
                    return;
                }
                resolvePromise(port);
            });
        });
    });
}

async function getFreePort() {
    for (let attempt = 0; attempt < PORT_ATTEMPTS; attempt += 1) {
        const port = await bindEphemeralPort();
        if (isAllowedPort(port)) {
            return port;
        }
    }
    throw new Error("could not reserve an allowed ephemeral port");
}

function secret(prefix) {
    return `${prefix}-${randomBytes(24).toString("hex")}`;
}

function delay(ms) {
    return new Promise((resolvePromise) => {
        setTimeout(resolvePromise, ms);
    });
}

function sleepSync(ms) {
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
}

function logTail(logFile) {
    try {
        return readFileSync(logFile, "utf8").slice(-LOG_TAIL_CHARS);
    } catch {
        return "(no poph log)";
    }
}

function writeState(state) {
    mkdirSync(dirname(state.statePath), { recursive: true, mode: 0o700 });
    const temporary = `${state.statePath}.tmp-${process.pid}-${Date.now()}`;
    writeFileSync(temporary, `${JSON.stringify(state, null, 2)}\n`, { mode: 0o600 });
    chmodSync(temporary, 0o600);
    renameSync(temporary, state.statePath);
    chmodSync(state.statePath, 0o600);
}

function readState(statePath) {
    assertNotLocalStackPath(statePath, "poph state file");
    const parsed = JSON.parse(readFileSync(statePath, "utf8"));
    if (parsed === null || typeof parsed !== "object" || parsed.schema !== STATE_SCHEMA) {
        throw new Error("invalid poph state file");
    }
    if (typeof parsed.binary !== "string" || typeof parsed.baseUrl !== "string" || !Number.isInteger(parsed.port)) {
        throw new Error("incomplete poph state file");
    }
    parsed.statePath = statePath;
    return parsed;
}

function baseEnv(root) {
    const home = join(root, "poph", "home");
    const tmp = join(root, "poph", "tmp");
    const env = {
        PATH: process.env.PATH ?? "/usr/bin:/bin",
        HOME: home,
        TMPDIR: tmp,
        XDG_CONFIG_HOME: join(home, ".config"),
        XDG_DATA_HOME: join(home, ".local", "share"),
        XDG_CACHE_HOME: join(home, ".cache"),
        LANG: "en_US.UTF-8",
        LC_ALL: "en_US.UTF-8",
    };
    for (const name of ["USER", "LOGNAME"]) {
        const value = process.env[name];
        if (typeof value === "string" && value !== "") {
            env[name] = value;
        }
    }
    return env;
}

function buildToml({ port, dataDir, jwksPath, hash }) {
    const lines = [
        "[server]",
        'address = "127.0.0.1"',
        `port = ${port}`,
        "",
        "[data]",
        `directory = ${JSON.stringify(dataDir)}`,
        "",
        "[log]",
        'level = "info"',
        'format = "readable"',
        "",
        "[llm]",
        'provider = "openai_compativel"',
        'url_base = "http://127.0.0.1:9/v1"',
        'key_env = "SMOKE_LLM_KEY"',
        "model_turn_refusal = false",
        'model = "smoke-model"',
        "",
        "[auth]",
        'mode = "token"',
        "pop_auth = false",
        "",
        "[auth.external]",
        'issuer = "https://issuer.invalid"',
        'audience = "smoke"',
        `jwks_file = ${JSON.stringify(jwksPath)}`,
        'org_claim = "org_id"',
        'roles_claim = "roles"',
        'scope_claim = "scope"',
        'name_claim = "name"',
        "clock_skew_seconds = 60",
        "",
        "[auth.external.levels]",
        'viewer = "read"',
        'operator = "write"',
        'manager = "write"',
        'admin = "admin"',
        'owner = "admin"',
        "",
        "[ui]",
        'default_locale = "en-US"',
        "",
        "[media]",
        'backend = "disk"',
        "",
        "[assistant]",
        "enabled = false",
        "",
        "[admin]",
        "global_tokens = [",
        `  { label = "smoke", hash = ${JSON.stringify(hash)} },`,
        "]",
    ];
    return `${lines.join("\n")}\n`;
}

function generateToken(binary, env, cwd) {
    const stdout = execFileSync(binary, ["token", "global", "--label", "smoke", "--json"], {
        cwd,
        env,
        encoding: "utf8",
        timeout: 60_000,
        maxBuffer: 1024 * 1024,
    });
    let parsed;
    try {
        parsed = JSON.parse(stdout);
    } catch {
        throw new Error("poph token global did not answer JSON");
    }
    const value = parsed["valor_do_token"];
    const hash = parsed["hash"];
    if (typeof value !== "string" || value === "" || typeof hash !== "string" || hash === "") {
        throw new Error("poph token global answered without the token value or hash");
    }
    return { value, hash };
}

function runMigrate(state) {
    const result = spawnSync(state.binary, ["--config", state.configPath, "migrate"], {
        cwd: state.pophDir,
        env: state.env,
        encoding: "utf8",
        timeout: 60_000,
    });
    appendFileSync(state.logFile, `${result.stdout ?? ""}${result.stderr ?? ""}`);
    if (result.error) {
        throw result.error;
    }
    if (result.status !== 0) {
        throw new Error(`poph migrate failed with status ${result.status}: ${logTail(state.logFile)}`);
    }
}

function isAlive(pid) {
    if (!Number.isInteger(pid) || pid <= 0) {
        return false;
    }
    try {
        process.kill(pid, 0);
        return true;
    } catch (error) {
        return error !== null && typeof error === "object" && error.code === "EPERM";
    }
}

function signalGroup(pid, signal) {
    try {
        process.kill(-pid, signal);
        return;
    } catch {
        void 0;
    }
    try {
        process.kill(pid, signal);
    } catch {
        void 0;
    }
}

async function waitHealthy(state) {
    const deadline = Date.now() + HEALTH_TIMEOUT_MS;
    let lastError = "no response";
    while (Date.now() < deadline) {
        try {
            const health = await fetch(`${state.baseUrl}/healthz`, { signal: AbortSignal.timeout(1000) });
            await health.text();
            if (health.status === 200) {
                const configResponse = await fetch(`${state.baseUrl}/admin/v1/ui-config`, {
                    signal: AbortSignal.timeout(1000),
                });
                const body = await configResponse.text();
                let parsed = null;
                try {
                    parsed = JSON.parse(body);
                } catch {
                    parsed = null;
                }
                if (
                    configResponse.status === 200 &&
                    parsed !== null &&
                    typeof parsed === "object" &&
                    typeof parsed.product_name === "string"
                ) {
                    return parsed;
                }
                lastError = "ui-config without a product_name string";
            } else {
                lastError = `healthz status ${health.status}`;
            }
        } catch (error) {
            lastError = error instanceof Error ? error.message : String(error);
        }
        if (state.pid !== null && !isAlive(state.pid)) {
            lastError = `server process exited (pid ${state.pid})`;
            break;
        }
        await delay(HEALTH_POLL_MS);
    }
    throw new Error(`disposable poph did not become healthy: ${lastError}; log tail: ${logTail(state.logFile)}`);
}

function startServer(state) {
    mkdirSync(dirname(state.logFile), { recursive: true });
    const fd = openSync(state.logFile, "a");
    let child;
    try {
        child = spawn(state.binary, ["--config", state.configPath, "serve"], {
            cwd: state.pophDir,
            env: state.env,
            detached: true,
            stdio: ["ignore", fd, fd],
        });
    } finally {
        closeSync(fd);
    }
    child.once("error", () => undefined);
    child.unref();
    state.pid = child.pid;
    writeState(state);
    return state.pid;
}

function stopServer(state) {
    const pid = state.pid;
    if (Number.isInteger(pid) && pid > 0) {
        if (isAlive(pid)) {
            signalGroup(pid, "SIGTERM");
            const deadline = Date.now() + STOP_TIMEOUT_MS;
            while (Date.now() < deadline && isAlive(pid)) {
                sleepSync(100);
            }
            if (isAlive(pid)) {
                signalGroup(pid, "SIGKILL");
                const killDeadline = Date.now() + 2000;
                while (Date.now() < killDeadline && isAlive(pid)) {
                    sleepSync(100);
                }
            }
        }
    }
    state.pid = null;
    if (existsSync(state.statePath)) {
        writeState(state);
    }
}

function summary(state) {
    return JSON.stringify({
        baseUrl: state.baseUrl,
        port: state.port,
        stateFile: state.statePath,
        pid: state.pid,
        logFile: state.logFile,
    });
}

function requireOption(options, name) {
    const value = options[name];
    if (typeof value !== "string" || value === "") {
        throw new Error(`missing option --${name}`);
    }
    return value;
}

async function startCommand(options) {
    const binary = resolve(requireOption(options, "binary"));
    const root = resolve(requireOption(options, "root"));
    const out = resolve(requireOption(options, "out"));
    assertNotLocalStackPath(root, "temporary directory");
    assertNotLocalStackPath(out, "output directory");
    if (!existsSync(binary)) {
        throw new Error(`poph binary not found: ${binary}`);
    }
    const binaryStat = statSync(binary);
    if (!binaryStat.isFile() || (binaryStat.mode & 0o111) === 0) {
        throw new Error(`poph binary is not executable: ${binary}`);
    }
    if (!existsSync(root) || !statSync(root).isDirectory()) {
        throw new Error(`temporary root is not a directory: ${root}`);
    }
    const pophDir = join(root, "poph");
    const homeDir = join(pophDir, "home");
    const tmpDir = join(pophDir, "tmp");
    const dataDir = join(pophDir, "data");
    for (const dir of [pophDir, homeDir, join(homeDir, ".config"), join(homeDir, ".local", "share"), join(homeDir, ".cache"), tmpDir, dataDir, join(out, "poph")]) {
        mkdirSync(dir, { recursive: true, mode: 0o700 });
    }
    const port = await getFreePort();
    const env = baseEnv(root);
    env.POPH_CIPHER_KEY = secret("smoke-cipher");
    env.EVOLUTION_API_KEY = secret("smoke-evolution");
    env.POPH_MEDIA_SIGNING_KEY = secret("smoke-media");
    env.SMOKE_LLM_KEY = secret("smoke-llm");
    const token = generateToken(binary, env, pophDir);
    const configPath = join(pophDir, "poph.toml");
    const jwksPath = join(pophDir, "jwks.json");
    writeFileSync(jwksPath, '{"keys":[]}\n', { mode: 0o600 });
    writeFileSync(configPath, buildToml({ port, dataDir, jwksPath, hash: token.hash }), { mode: 0o600 });
    const statePath = join(pophDir, "state.json");
    const state = {
        schema: STATE_SCHEMA,
        statePath,
        binary,
        rootDir: root,
        pophDir,
        outDir: out,
        configPath,
        dataDir,
        jwksPath,
        port,
        baseUrl: `http://127.0.0.1:${port}`,
        token: token.value,
        pid: null,
        env,
        logFile: join(out, "poph", `poph-${port}.log`),
        startedAt: new Date().toISOString(),
    };
    try {
        runMigrate(state);
        startServer(state);
        await waitHealthy(state);
    } catch (error) {
        stopServer(state);
        throw error;
    }
    process.stdout.write(`${summary(state)}\n`);
}

function stopCommand(options) {
    const state = readState(resolve(requireOption(options, "state")));
    stopServer(state);
    process.stdout.write(`${summary(state)}\n`);
}

async function restartCommand(options) {
    const state = readState(resolve(requireOption(options, "state")));
    stopServer(state);
    try {
        startServer(state);
        await waitHealthy(state);
    } catch (error) {
        stopServer(state);
        throw error;
    }
    process.stdout.write(`${summary(state)}\n`);
}

function parseFlags(argv) {
    const options = {};
    const positional = [];
    for (let index = 0; index < argv.length; index += 1) {
        const token = argv[index];
        if (token.startsWith("--")) {
            const value = argv[index + 1];
            if (value === undefined) {
                throw new Error(`missing value for ${token}`);
            }
            options[token.slice(2)] = value;
            index += 1;
        } else {
            positional.push(token);
        }
    }
    return { options, positional };
}

async function main() {
    const [command, ...rest] = process.argv.slice(2);
    if (command === "start") {
        await startCommand(parseFlags(rest).options);
        return;
    }
    if (command === "stop") {
        stopCommand(parseFlags(rest).options);
        return;
    }
    if (command === "restart") {
        await restartCommand(parseFlags(rest).options);
        return;
    }
    if (command === "check-path") {
        const { positional } = parseFlags(rest);
        const [path, label] = positional;
        if (path === undefined || label === undefined) {
            throw new Error("usage: poph.mjs check-path <path> <label>");
        }
        assertNotLocalStackPath(path, label);
        return;
    }
    throw new Error("usage: poph.mjs <start|stop|restart|check-path> ...");
}

main().catch((error) => {
    const message = error instanceof Error ? error.message : String(error);
    process.stderr.write(`poph-control: ${message}\n`);
    process.exit(1);
});
