import { appendFileSync, existsSync, mkdirSync, readFileSync, writeFileSync, writeSync } from "node:fs";
import { createServer } from "node:http";
import { dirname } from "node:path";

const tracePath = process.env.FAKE_SERVE_TRACE ?? "";

function trace(event, detail = {}) {
    if (tracePath === "") {
        return;
    }
    try {
        mkdirSync(dirname(tracePath), { recursive: true });
        appendFileSync(tracePath, `${JSON.stringify({ at: Date.now(), pid: process.pid, event, ...detail })}\n`);
    } catch {
        void 0;
    }
}

function emit(fd, text) {
    try {
        writeSync(fd, text);
    } catch {
        void 0;
    }
}

const argv = process.argv.slice(2);

if (argv.includes("--version")) {
    if (process.env.FAKE_SERVE_VERSION_FAIL === "1") {
        emit(2, "version check failed\n");
        process.exit(1);
    }
    emit(1, `${process.env.FAKE_SERVE_VERSION_TEXT ?? "poph 9.9.9"}\n`);
    process.exit(0);
}

trace("start", { args: argv });

function readConfigPort() {
    const index = argv.indexOf("--config");
    if (index < 0) {
        return null;
    }
    const configPath = argv[index + 1];
    if (configPath === undefined) {
        return null;
    }
    try {
        const lines = readFileSync(configPath, "utf8").split(/\r?\n/);
        let section = "";
        for (const line of lines) {
            const trimmed = line.trim();
            if (trimmed.startsWith("[") && trimmed.endsWith("]")) {
                section = trimmed.slice(1, -1);
                continue;
            }
            if (section !== "server") {
                continue;
            }
            const match = trimmed.match(/^port\s*=\s*(\d+)\s*$/);
            if (match !== null) {
                return Number(match[1]);
            }
        }
    } catch {
        return null;
    }
    return null;
}

const port = Number(process.env.FAKE_SERVE_PORT ?? readConfigPort() ?? "0");
const mode = process.env.FAKE_SERVE_MODE ?? "normal";

if (mode === "port-busy" || process.env.FAKE_SERVE_PORT_BUSY === "1") {
    trace("port-busy");
    emit(2, `could not open 127.0.0.1:${port}: Address already in use (os error 98)\n`);
    process.exit(1);
}

const crashOnceFile = process.env.FAKE_SERVE_CRASH_ONCE_FILE ?? "";
let shouldCrashOnce = false;
if (crashOnceFile !== "") {
    if (existsSync(crashOnceFile)) {
        shouldCrashOnce = false;
    } else {
        try {
            writeFileSync(crashOnceFile, "crashed\n", { mode: 0o600 });
        } catch {
            void 0;
        }
        shouldCrashOnce = true;
    }
}

let sawHealthRequest = false;
let sawConfigRequest = false;
let crashScheduled = false;
let stopped = false;

function crashNow() {
    trace("crash");
    emit(2, "simulated crash\n");
    process.exit(1);
}

function scheduleCrash() {
    if (crashScheduled) {
        return;
    }
    crashScheduled = true;
    const configured = Number(process.env.FAKE_SERVE_CRASH_AFTER_MS ?? "0");
    if (shouldCrashOnce) {
        setTimeout(crashNow, configured > 0 ? configured : 25);
        return;
    }
    if (configured > 0) {
        setTimeout(crashNow, configured);
    }
}

function shutdown(code) {
    if (stopped) {
        return;
    }
    stopped = true;
    trace("shutdown", { code });
    try {
        server.close();
    } catch {
        void 0;
    }
    process.exit(code);
}

const server = createServer((request, response) => {
    const url = request.url ?? "";
    if (url === "/healthz") {
        if (!sawHealthRequest) {
            sawHealthRequest = true;
            trace("health-request");
        }
        if (mode === "health-fail") {
            response.writeHead(503, { "content-type": "text/plain" });
            response.end("unavailable\n");
            return;
        }
        response.writeHead(200, { "content-type": "application/json" });
        response.end(JSON.stringify({ status: "ok" }));
        return;
    }
    if (url === "/admin/v1/ui-config") {
        if (!sawConfigRequest) {
            sawConfigRequest = true;
            trace("ui-config-request");
        }
        if (mode === "ui-config-fail") {
            response.writeHead(500, { "content-type": "text/plain" });
            response.end("broken\n");
            return;
        }
        response.writeHead(200, { "content-type": "application/json" });
        response.end(JSON.stringify({ product_name: "POP Harness", login_url: "" }));
        scheduleCrash();
        return;
    }
    response.writeHead(404, { "content-type": "text/plain" });
    response.end("not found\n");
});

server.once("error", (error) => {
    emit(2, `listen error: ${error.message}\n`);
    process.exit(1);
});

process.stdin.resume();
process.stdin.on("end", () => {
    trace("stdin-eof");
    if (process.env.FAKE_SERVE_IGNORE_STDIN_EOF === "1") {
        return;
    }
    shutdown(0);
});
process.stdin.on("error", () => {
    trace("stdin-error");
});

process.on("SIGINT", () => {
    trace("SIGINT");
    if (process.env.FAKE_SERVE_IGNORE_SIGINT === "1") {
        return;
    }
    shutdown(0);
});

process.on("SIGTERM", () => {
    trace("SIGTERM");
    if (process.env.FAKE_SERVE_IGNORE_SIGTERM === "1") {
        return;
    }
    shutdown(0);
});

server.listen(port, "127.0.0.1", () => {
    const address = server.address();
    const actualPort = typeof address === "object" && address !== null ? address.port : port;
    trace("listen", { port: actualPort });
    emit(1, `listening on http://127.0.0.1:${actualPort}\n`);
    const repeatLines = Number(process.env.FAKE_SERVE_LOG_LINES ?? "0");
    const pad = "p".repeat(Number(process.env.FAKE_SERVE_PAD ?? "0"));
    for (let index = 0; index < repeatLines; index += 1) {
        emit(1, `log line ${index} ${pad}\n`);
    }
    emit(1, "Authorization: Bearer fake-token-abcdef0123456789\n");
    emit(1, "api_key=fake-api-key-112233445566\n");
    emit(1, `token=${process.env.POPH_DESKTOP_LLM_KEY ?? "missing-llm-key"}\n`);
    emit(1, `secret=${process.env.FAKE_SERVE_SECRET ?? "missing-shared-secret"}\n`);
});
