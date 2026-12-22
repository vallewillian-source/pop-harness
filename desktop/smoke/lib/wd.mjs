import { spawn } from "node:child_process";
import { closeSync, mkdirSync, openSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { createServer, connect as tcpConnect } from "node:net";
import { basename, join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";

export class WebDriverError extends Error {
    constructor(status, body, method, path) {
        super(`webdriver ${method} ${path} failed with status ${status}: ${String(body).slice(0, 600)}`);
        this.status = status;
        this.body = body;
    }
}

function listen(server, port) {
    return new Promise((resolvePromise, rejectPromise) => {
        server.once("error", rejectPromise);
        server.listen(port, "127.0.0.1", () => resolvePromise());
    });
}

function closeServer(server) {
    return new Promise((resolvePromise) => {
        server.close(() => resolvePromise());
    });
}

export async function freePortPair() {
    const first = createServer();
    await listen(first, 0);
    const firstPort = first.address().port;
    const second = createServer();
    await listen(second, 0);
    const secondPort = second.address().port;
    await closeServer(first);
    await closeServer(second);
    return [firstPort, secondPort];
}

export async function waitForPort(port, timeoutMs = 15000) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        const ok = await new Promise((resolvePromise) => {
            const socket = tcpConnect({ host: "127.0.0.1", port });
            const finish = (value) => {
                socket.destroy();
                resolvePromise(value);
            };
            socket.once("connect", () => finish(true));
            socket.once("error", () => finish(false));
            socket.setTimeout(500, () => finish(false));
        });
        if (ok) {
            return;
        }
        await delay(100);
    }
    throw new Error(`port ${port} did not open`);
}

export function readProcessArgs(pid) {
    try {
        const raw = readFileSync(`/proc/${pid}/cmdline`, "utf8");
        return raw.split("\0").filter((part) => part !== "");
    } catch {
        return null;
    }
}

export function listProcesses() {
    const entries = [];
    for (const name of readdirSync("/proc")) {
        if (!/^\d+$/.test(name)) {
            continue;
        }
        const pid = Number(name);
        const args = readProcessArgs(pid);
        if (args === null || args.length === 0) {
            continue;
        }
        let ppid = null;
        try {
            const stat = readFileSync(`/proc/${name}/stat`, "utf8");
            const close = stat.lastIndexOf(")");
            const fields = stat.slice(close + 2).split(" ");
            ppid = Number(fields[1]);
        } catch {
            ppid = null;
        }
        entries.push({ pid, ppid, args, executable: basename(args[0]) });
    }
    return entries;
}

export function pidsByUserData(userData) {
    return listProcesses()
        .filter((entry) => entry.args.includes("--pop-user-data") && entry.args.includes(userData))
        .map((entry) => entry.pid);
}

export function isAlive(pid) {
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

export class Driver {
    constructor(baseUrl) {
        this.baseUrl = baseUrl;
        this.sessionId = null;
    }

    async request(method, path, data, timeoutMs = 120000) {
        const url = `${this.baseUrl}${path}`;
        const init = { method, headers: {} };
        if (data !== undefined) {
            init.body = JSON.stringify(data);
            init.headers["content-type"] = "application/json";
        }
        let response;
        try {
            response = await fetch(url, { ...init, signal: AbortSignal.timeout(timeoutMs) });
        } catch (error) {
            throw new WebDriverError(0, error instanceof Error ? error.message : String(error), method, path);
        }
        const text = await response.text();
        let parsed = null;
        try {
            parsed = text === "" ? {} : JSON.parse(text);
        } catch {
            parsed = { value: text };
        }
        if (!response.ok) {
            throw new WebDriverError(response.status, text, method, path);
        }
        return parsed;
    }

    async createSession(application, args) {
        const match = { "tauri:options": { application, args: [...args] } };
        let lastError = null;
        for (let attempt = 0; attempt < 3; attempt += 1) {
            try {
                const response = await this.request("POST", "/session", {
                    capabilities: { alwaysMatch: match },
                });
                const value = response.value ?? response;
                this.sessionId = value.sessionId ?? response.sessionId ?? null;
                if (this.sessionId === null) {
                    throw new Error(`session response without an id: ${JSON.stringify(response).slice(0, 300)}`);
                }
                return response;
            } catch (error) {
                lastError = error;
                if (error instanceof WebDriverError && error.status !== 0) {
                    break;
                }
                await delay(500);
            }
        }
        throw lastError;
    }

    sessionPath(suffix) {
        return `/session/${this.sessionId}${suffix}`;
    }

    async getValue(path, timeoutMs = 120000) {
        const response = await this.request("GET", this.sessionPath(path), undefined, timeoutMs);
        return response.value;
    }

    async postValue(path, data, timeoutMs = 120000) {
        const response = await this.request("POST", this.sessionPath(path), data, timeoutMs);
        return response.value;
    }

    async url() {
        return this.getValue("/url");
    }

    async title() {
        return this.getValue("/title");
    }

    async handles() {
        return this.getValue("/window/handles");
    }

    async refresh() {
        return this.postValue("/refresh", {});
    }

    async navigate(url) {
        return this.postValue("/url", { url });
    }

    async executeSync(script, args = [], timeoutMs = 120000) {
        return this.postValue(
            "/execute/sync",
            { script, args: args === undefined ? [] : args },
            timeoutMs,
        );
    }

    async executeAsync(script, args = [], timeoutMs = 120000) {
        return this.postValue(
            "/execute/async",
            { script, args: args === undefined ? [] : args },
            timeoutMs,
        );
    }

    async screenshot(path) {
        const encoded = await this.getValue("/screenshot");
        const bytes = Buffer.from(encoded, "base64");
        writeFileSync(path, bytes);
        return bytes.length;
    }

    async setTimeouts({ script = 120000, pageLoad = 60000 } = {}) {
        try {
            await this.postValue("/timeouts", { script, pageLoad, implicit: 0 });
        } catch {
            void 0;
        }
    }

    async deleteSession() {
        if (this.sessionId === null) {
            return;
        }
        const id = this.sessionId;
        this.sessionId = null;
        try {
            await this.request("DELETE", `/session/${id}`, undefined, 10000);
        } catch {
            void 0;
        }
    }
}

export class AppSession {
    constructor(options) {
        this.options = options;
        this.driver = null;
        this.proc = null;
        this.pid = null;
        this.port = null;
        this.nativePort = null;
        this.startedAt = Date.now();
    }

    async launch() {
        const { tauriDriver, nativeDriver, logDir, label, application, args, env } = this.options;
        mkdirSync(logDir, { recursive: true });
        this.logFile = join(logDir, `tauri-driver-${label}.log`);
        const [port, nativePort] = await freePortPair();
        this.port = port;
        this.nativePort = nativePort;
        const fd = openSync(this.logFile, "a");
        try {
            this.proc = spawn(
                tauriDriver,
                [
                    "--port",
                    String(port),
                    "--native-port",
                    String(nativePort),
                    "--native-driver",
                    nativeDriver,
                ],
                {
                    env,
                    detached: true,
                    stdio: ["ignore", fd, fd],
                },
            );
        } finally {
            closeSync(fd);
        }
        await waitForPort(port, 15000);
        await waitForPort(nativePort, 15000);
        await delay(200);
        this.driver = new Driver(`http://127.0.0.1:${port}`);
        try {
            await this.driver.createSession(application, args);
            await this.driver.setTimeouts();
        } catch (error) {
            await this.close();
            throw error;
        }
        await this.waitForPid();
        return this;
    }

    async waitForPid(timeoutMs = 15000) {
        const userData = this.options.userData;
        if (typeof userData !== "string" || userData === "") {
            return null;
        }
        const deadline = Date.now() + timeoutMs;
        while (Date.now() < deadline) {
            const pids = pidsByUserData(userData);
            if (pids.length > 0) {
                this.pid = pids[0];
                return this.pid;
            }
            await delay(100);
        }
        return null;
    }

    appPids() {
        const userData = this.options.userData;
        if (typeof userData !== "string" || userData === "") {
            return [];
        }
        return pidsByUserData(userData);
    }

    async waitForExit(timeoutMs = 20000) {
        const deadline = Date.now() + timeoutMs;
        while (Date.now() < deadline) {
            if (this.appPids().length === 0) {
                return true;
            }
            await delay(150);
        }
        return false;
    }

    async gracefulQuit(timeoutMs = 20000) {
        if (this.driver !== null && this.driver.sessionId !== null) {
            try {
                await this.driver.executeAsync(
                    "const done = arguments[arguments.length - 1]; window.__TAURI_INTERNALS__.invoke(\"smoke_menu_event\", { action: \"quit\" }).then(function(){ done(true); }, function(error){ done(String(error)); });",
                    [],
                    8000,
                );
            } catch {
                void 0;
            }
        }
        return this.waitForExit(timeoutMs);
    }

    async close() {
        if (this.driver !== null) {
            await this.driver.deleteSession();
            this.driver = null;
        }
        if (this.proc !== null && this.proc.pid !== undefined) {
            signalGroup(this.proc.pid, "SIGTERM");
            const deadline = Date.now() + 3000;
            while (Date.now() < deadline && isAlive(this.proc.pid)) {
                await delay(100);
            }
            if (isAlive(this.proc.pid)) {
                signalGroup(this.proc.pid, "SIGKILL");
            }
            this.proc = null;
        }
        for (const pid of this.appPids()) {
            try {
                process.kill(pid, "SIGTERM");
            } catch {
                void 0;
            }
        }
        const deadline = Date.now() + 5000;
        while (Date.now() < deadline && this.appPids().length > 0) {
            await delay(100);
        }
        for (const pid of this.appPids()) {
            try {
                process.kill(pid, "SIGKILL");
            } catch {
                void 0;
            }
        }
    }
}
