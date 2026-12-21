import { spawnSync } from "node:child_process";
import {
    chmodSync,
    copyFileSync,
    cpSync,
    existsSync,
    mkdirSync,
    readFileSync,
    readdirSync,
    rmSync,
    writeFileSync,
} from "node:fs";
import { createServer, connect as tcpConnect } from "node:net";
import { dirname, join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { startFakeLlm, STUB_KEY } from "../../../desktop/smoke/fake-llm.mjs";
import { readNotifierRecords, waitForNotifierRecord } from "../../../desktop/smoke/fake-notifier.mjs";
import { AppSession, listProcesses, pidsByUserData } from "./wd.mjs";
import { Page } from "./page.mjs";

export { readNotifierRecords, waitForNotifierRecord };
export { listProcesses, pidsByUserData };

export function readJson(path) {
    return JSON.parse(readFileSync(path, "utf8"));
}

export function writeJson(path, value) {
    writeFileSync(path, `${JSON.stringify(value, null, 2)}\n`, "utf8");
}

export function ensureDir(path, mode = 0o755) {
    mkdirSync(path, { recursive: true, mode });
    try {
        chmodSync(path, mode);
    } catch {
        void 0;
    }
}

export function notifierLogPath(root) {
    return join(root, "notifier.log");
}

export function openLogPath(root) {
    return join(root, "open.log");
}

export function fakeBinDir(root) {
    return join(root, "fake-bin");
}

export function installFakeOpener(ctx) {
    const dir = fakeBinDir(ctx.root);
    ensureDir(dir);
    const source = join(ctx.desktopDir, "smoke", "fake-opener.sh");
    for (const name of ["xdg-open", "open"]) {
        const target = join(dir, name);
        copyFileSync(source, target);
        chmodSync(target, 0o755);
    }
}

export function createDisposablePoph(ctx) {
    const result = spawnSync(
        process.execPath,
        [ctx.pophControl, "start", "--binary", ctx.poph, "--root", ctx.root, "--out", ctx.out],
        { encoding: "utf8", timeout: 120000, maxBuffer: 4 * 1024 * 1024 },
    );
    if (result.error) {
        throw result.error;
    }
    if (result.status !== 0) {
        throw new Error(`could not start disposable poph: ${result.stderr || result.stdout}`);
    }
    const lines = String(result.stdout)
        .split("\n")
        .map((line) => line.trim())
        .filter((line) => line !== "");
    const last = lines[lines.length - 1] ?? "";
    let summary;
    try {
        summary = JSON.parse(last);
    } catch {
        throw new Error(`disposable poph did not print a JSON summary: ${last}`);
    }
    const statePath = summary.stateFile ?? join(ctx.root, "poph", "state.json");
    const state = readJson(statePath);
    state.statePath = statePath;
    return { summary, statePath, state };
}

export function pophControl(ctx, command) {
    const result = spawnSync(process.execPath, [ctx.pophControl, command, "--state", ctx.statePath], {
        encoding: "utf8",
        timeout: 60000,
    });
    if (result.error) {
        throw result.error;
    }
    if (result.status !== 0) {
        throw new Error(`poph control ${command} failed: ${result.stderr || result.stdout}`);
    }
    return result.stdout;
}

export function readPophState(ctx) {
    return readJson(ctx.statePath);
}

export function collectSecrets(state) {
    const secrets = new Set();
    if (typeof state.token === "string" && state.token !== "") {
        secrets.add(state.token);
    }
    secrets.add(STUB_KEY);
    if (state.env !== null && typeof state.env === "object") {
        for (const key of ["POPH_CIPHER_KEY", "EVOLUTION_API_KEY", "POPH_MEDIA_SIGNING_KEY", "SMOKE_LLM_KEY"]) {
            const value = state.env[key];
            if (typeof value === "string" && value.length >= 8) {
                secrets.add(value);
            }
        }
    }
    return [...secrets];
}

export function sanitizeText(text, secrets) {
    let out = text;
    for (const secret of secrets) {
        if (typeof secret === "string" && secret !== "") {
            out = out.split(secret).join("[redacted]");
        }
    }
    return out;
}

export function sanitizeFile(path, secrets) {
    if (!existsSync(path)) {
        return;
    }
    const raw = readFileSync(path, "utf8");
    const clean = sanitizeText(raw, secrets);
    writeFileSync(path, clean, "utf8");
}

export function copySanitized(source, target, secrets) {
    if (!existsSync(source)) {
        return false;
    }
    ensureDir(dirname(target));
    const clean = sanitizeText(readFileSync(source, "utf8"), secrets);
    writeFileSync(target, clean, "utf8");
    return true;
}

export function prepareProfiles(ctx) {
    const base = join(ctx.root, "profiles");
    ensureDir(base);
    const prompt = join(base, "prompt");
    const local = join(base, "local");
    const fixed = join(base, "fixed");
    for (const dir of [prompt, local, fixed]) {
        rmSync(dir, { recursive: true, force: true });
    }
    cpSync(join(ctx.desktopDir, "products", "pop-harness"), prompt, { recursive: true });
    cpSync(join(ctx.desktopDir, "products", "pop-harness"), local, { recursive: true });
    cpSync(join(ctx.desktopDir, "products", "test-fixed"), fixed, { recursive: true });
    const promptJson = join(prompt, "product.json");
    const promptProfile = readJson(promptJson);
    if (promptProfile.server && typeof promptProfile.server === "object") {
        delete promptProfile.server.local;
    }
    writeJson(promptJson, promptProfile);
    const fixedJson = join(fixed, "product.json");
    const fixedProfile = readJson(fixedJson);
    fixedProfile.server.url = ctx.baseUrl;
    writeJson(fixedJson, fixedProfile);
    return { prompt, local, fixed };
}

function buildEnvironment(ctx, scenarioEnv, overrides) {
    const env = {};
    for (const [key, value] of Object.entries(process.env)) {
        if (typeof value === "string") {
            env[key] = value;
        }
    }
    for (const key of [
        "DBUS_SESSION_BUS_ADDRESS",
        "DBUS_STARTER_ADDRESS",
        "DBUS_STARTER_BUS_TYPE",
        "WAYLAND_DISPLAY",
        "XDG_SESSION_TYPE",
        "XDG_CURRENT_DESKTOP",
        "XDG_SESSION_DESKTOP",
        "DESKTOP_SESSION",
    ]) {
        delete env[key];
    }
    const basePath = env.PATH ?? "/usr/bin:/bin";
    for (const [key, value] of Object.entries(scenarioEnv)) {
        env[key] = value;
    }
    env.PATH = `${fakeBinDir(ctx.root)}:${basePath}`;
    env.GDK_BACKEND = "x11";
    env.LANG = "C.UTF-8";
    env.LC_ALL = "C.UTF-8";
    env.NO_AT_BRIDGE = "1";
    env.POPH_SERVER_BIN_DIR = ctx.serverBinDir;
    env.POPH_SMOKE_FAKE_NOTIFIER_LOG = notifierLogPath(ctx.root);
    env.POPH_SMOKE_OPEN_LOG = openLogPath(ctx.root);
    env.POPH_SMOKE_HOOKS = "1";
    for (const [key, value] of Object.entries(overrides ?? {})) {
        if (value === null || value === undefined) {
            delete env[key];
        } else {
            env[key] = value;
        }
    }
    return env;
}

export function scenarioEnvironment(ctx, scenario) {
    const base = join(ctx.root, "env", scenario);
    const home = join(base, "home");
    const dirs = {
        base,
        home,
        config: join(base, "xdg-config"),
        data: join(base, "xdg-data"),
        cache: join(base, "xdg-cache"),
        runtime: join(base, "xdg-runtime"),
        tmp: join(base, "tmp"),
        downloads: join(home, "Downloads"),
    };
    ensureDir(home, 0o700);
    ensureDir(dirs.config, 0o700);
    ensureDir(dirs.data, 0o700);
    ensureDir(dirs.cache, 0o700);
    ensureDir(dirs.runtime, 0o700);
    ensureDir(dirs.tmp, 0o700);
    ensureDir(dirs.downloads, 0o700);
    return {
        dirs,
        values: {
            HOME: dirs.home,
            XDG_CONFIG_HOME: dirs.config,
            XDG_DATA_HOME: dirs.data,
            XDG_CACHE_HOME: dirs.cache,
            XDG_RUNTIME_DIR: dirs.runtime,
            XDG_DOWNLOAD_DIR: dirs.downloads,
            TMPDIR: dirs.tmp,
        },
    };
}

export async function launchApp(ctx, options) {
    const scenario = options.scenario;
    const scenarioEnv = options.reuseEnv ?? scenarioEnvironment(ctx, scenario);
    const userData = join(ctx.root, "userdata", options.userDataName ?? scenario);
    ensureDir(userData, 0o700);
    const serverData = options.serverDataName
        ? join(ctx.root, "serverdata", options.serverDataName)
        : options.serverDataDir ?? null;
    if (serverData !== null) {
        ensureDir(serverData, 0o700);
    }
    const profileDir = ctx.profiles[options.profile];
    if (typeof profileDir !== "string") {
        throw new Error(`unknown profile: ${options.profile}`);
    }
    const args = [
        "--pop-product",
        profileDir,
        "--pop-user-data",
        userData,
        "--pop-smoke-notifier",
        "--pop-smoke-hooks",
    ];
    if (serverData !== null) {
        args.push("--pop-server-data", serverData);
    }
    if (Array.isArray(options.extraArgs)) {
        args.push(...options.extraArgs);
    }
    const env = buildEnvironment(ctx, scenarioEnv.values, options.envOverrides);
    const label = options.logLabel ?? `${scenario}-${ctx.nextLaunch()}`;
    const session = new AppSession({
        tauriDriver: ctx.tauriDriver,
        nativeDriver: ctx.nativeDriver,
        logDir: join(ctx.out, "logs"),
        label,
        application: ctx.appBin,
        args,
        env,
        userData,
    });
    await session.launch();
    return {
        session,
        page: new Page(session.driver),
        userData,
        serverData,
        env,
        scenarioEnv,
        profileDir,
    };
}

export function readOpenLog(root) {
    const path = openLogPath(root);
    if (!existsSync(path)) {
        return [];
    }
    return readFileSync(path, "utf8")
        .split("\n")
        .map((line) => line.trim())
        .filter((line) => line !== "");
}

export async function waitForOpenedUrl(root, url, timeoutMs = 15000) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        if (readOpenLog(root).includes(url)) {
            return true;
        }
        await delay(120);
    }
    throw new Error(`timed out waiting for the fake opener to log ${url}; saw ${JSON.stringify(readOpenLog(root))}`);
}

export function pidsForConfig(configPath) {
    return listProcesses()
        .filter((entry) => entry.args.includes(configPath))
        .map((entry) => entry.pid);
}

export async function expectNoLocalPophProcess(serverData, timeoutMs = 20000) {
    const configPath = join(serverData, "poph.toml");
    const deadline = Date.now() + timeoutMs;
    let found = [];
    while (Date.now() < deadline) {
        found = pidsForConfig(configPath);
        if (found.length === 0) {
            return;
        }
        await delay(150);
    }
    throw new Error(`local poph process still running for ${configPath}: ${found.join(", ")}`);
}

export async function expectPortClosed(port, timeoutMs = 20000) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        const closed = await new Promise((resolvePromise) => {
            const client = tcpConnect({ host: "127.0.0.1", port });
            const finish = (value) => {
                client.destroy();
                resolvePromise(value);
            };
            client.once("connect", () => finish(false));
            client.once("error", () => finish(true));
            client.setTimeout(1000, () => finish(true));
        });
        if (closed) {
            return;
        }
        await delay(150);
    }
    throw new Error(`port ${port} is still open`);
}

export async function expectHealthz(origin, timeoutMs = 30000) {
    const deadline = Date.now() + timeoutMs;
    let lastStatus = 0;
    while (Date.now() < deadline) {
        try {
            const response = await fetch(`${origin}/healthz`, { signal: AbortSignal.timeout(2000) });
            await response.text();
            lastStatus = response.status;
            if (response.status === 200) {
                return;
            }
        } catch {
            lastStatus = 0;
        }
        await delay(200);
    }
    throw new Error(`healthz did not answer 200 at ${origin} (last status ${lastStatus})`);
}

export function readLocalStateFile(serverData) {
    const parsed = readJson(join(serverData, "state.json"));
    return {
        status: typeof parsed.status === "string" ? parsed.status : "",
        port: typeof parsed.port === "number" ? parsed.port : null,
        version: typeof parsed.version === "string" ? parsed.version : null,
    };
}

export function localOriginFor(serverData) {
    const state = readLocalStateFile(serverData);
    if (state.port === null) {
        throw new Error(`local state in ${serverData} has no port`);
    }
    return `http://127.0.0.1:${state.port}`;
}

export function localSetupStateExists(serverData) {
    return existsSync(join(serverData, "poph.toml")) && existsSync(join(serverData, "state.json"));
}

export async function occupyDefaultLocalPorts() {
    const bound = [];
    for (let port = 7480; port <= 7499; port += 1) {
        const server = createServer();
        const ok = await new Promise((resolvePromise) => {
            server.once("error", () => resolvePromise(false));
            server.listen(port, "127.0.0.1", () => resolvePromise(true));
        });
        if (ok) {
            bound.push(server);
        }
    }
    return async () => {
        for (const server of bound) {
            await new Promise((resolvePromise) => {
                server.close(() => resolvePromise());
            });
        }
    };
}

export async function startSmokeFakeLlm() {
    return startFakeLlm();
}

export function processTree(rootPid) {
    const processes = listProcesses();
    const children = new Map();
    for (const entry of processes) {
        if (entry.ppid === null) {
            continue;
        }
        const list = children.get(entry.ppid) ?? [];
        list.push(entry);
        children.set(entry.ppid, list);
    }
    const byPid = new Map(processes.map((entry) => [entry.pid, entry]));
    const ordered = [];
    const queue = [rootPid];
    while (queue.length > 0) {
        const pid = queue.shift();
        const entry = byPid.get(pid);
        if (entry !== undefined) {
            ordered.push(entry);
        }
        for (const child of children.get(pid) ?? []) {
            queue.push(child.pid);
        }
    }
    return ordered;
}

export function processStatus(pid) {
    const raw = readFileSync(`/proc/${pid}/status`, "utf8");
    const fields = {};
    for (const line of raw.split("\n")) {
        const index = line.indexOf(":");
        if (index === -1) {
            continue;
        }
        const key = line.slice(0, index);
        if (["Name", "Pid", "PPid", "NoNewPrivs", "Seccomp", "CapEff", "NSpid"].includes(key)) {
            fields[key] = line.slice(index + 1).trim();
        }
    }
    const cmdline = readFileSync(`/proc/${pid}/cmdline`, "utf8")
        .split("\0")
        .filter((part) => part !== "")
        .join(" ");
    return { fields, cmdline };
}

export function killPophForRoot(ctx) {
    const marker = join(ctx.root, "serverdata");
    for (const entry of listProcesses()) {
        if (entry.executable !== "poph") {
            continue;
        }
        if (entry.args.some((arg) => arg.startsWith(marker))) {
            try {
                process.kill(entry.pid, "SIGTERM");
            } catch {
                void 0;
            }
        }
    }
}

export function listScreenshots(dir) {
    if (!existsSync(dir)) {
        return [];
    }
    return readdirSync(dir).sort();
}

export async function waitForUserDataProcessGone(userData, timeoutMs = 20000) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        if (pidsByUserData(userData).length === 0) {
            return;
        }
        await delay(150);
    }
    throw new Error(`process still running for user data ${userData}`);
}
