import { spawn, spawnSync } from "node:child_process";
import { appendFileSync, createWriteStream, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { setTimeout as delay } from "node:timers/promises";

export const PLATFORMS = ["mac", "win", "linux"];

export function platformFromNodePlatform(nodePlatform) {
    if (nodePlatform === "darwin") {
        return "mac";
    }
    if (nodePlatform === "win32") {
        return "win";
    }
    if (nodePlatform === "linux") {
        return "linux";
    }
    throw new Error(`unsupported platform: ${nodePlatform}`);
}

export function parseArgs(argv) {
    const options = {};
    const valueFlags = new Set(["app-bin", "out", "platform", "first-run-ms", "timeout-ms"]);
    for (let index = 0; index < argv.length; index += 1) {
        const token = argv[index];
        if (token === "--keep") {
            options.keep = true;
            continue;
        }
        if (!token.startsWith("--")) {
            throw new Error(`unexpected argument: ${token}`);
        }
        const name = token.slice(2);
        if (!valueFlags.has(name)) {
            throw new Error(`unknown option: ${token}`);
        }
        const value = argv[index + 1];
        if (value === undefined || value.startsWith("--")) {
            throw new Error(`missing value for ${token}`);
        }
        options[name] = value;
        index += 1;
    }
    return options;
}

function parseMilliseconds(value, fallback, name) {
    if (value === undefined) {
        return fallback;
    }
    if (!/^[0-9]+$/.test(value)) {
        throw new Error(`invalid ${name}: ${value}`);
    }
    const parsed = Number.parseInt(value, 10);
    if (parsed <= 0) {
        throw new Error(`invalid ${name}: ${value}`);
    }
    return parsed;
}

export function resolveAppBinary(appBin, platform) {
    if (!existsSync(appBin)) {
        throw new Error(`app binary not found: ${appBin}`);
    }
    const info = statSync(appBin);
    if (!info.isDirectory()) {
        return appBin;
    }
    if (platform !== "mac") {
        throw new Error(`app binary must be a file: ${appBin}`);
    }
    let executable = "pop-harness";
    const plist = path.join(appBin, "Contents", "Info.plist");
    if (existsSync(plist)) {
        const match = readFileSync(plist, "utf8").match(/<key>CFBundleExecutable<\/key>\s*<string>([^<]+)<\/string>/);
        if (match !== null) {
            executable = match[1].trim();
        }
    }
    const binary = path.join(appBin, "Contents", "MacOS", executable);
    if (!existsSync(binary)) {
        throw new Error(`app executable not found: ${binary}`);
    }
    return binary;
}

export function resolveOptions(argv, nodePlatform, cwd = process.cwd()) {
    const options = parseArgs(argv);
    if (typeof options["app-bin"] !== "string" || options["app-bin"] === "") {
        throw new Error("missing option --app-bin");
    }
    if (typeof options.out !== "string" || options.out === "") {
        throw new Error("missing option --out");
    }
    const platform = typeof options.platform === "string" && options.platform !== ""
        ? options.platform
        : platformFromNodePlatform(nodePlatform);
    if (!PLATFORMS.includes(platform)) {
        throw new Error(`unknown platform: ${platform}`);
    }
    const appBin = resolveAppBinary(path.resolve(cwd, options["app-bin"]), platform);
    return {
        platform,
        appBin,
        outDir: path.resolve(cwd, options.out),
        firstRunMs: parseMilliseconds(options["first-run-ms"], 4000, "first-run-ms"),
        timeoutMs: parseMilliseconds(options["timeout-ms"], 90000, "timeout-ms"),
        keep: options.keep === true,
    };
}

export function settingsFor(origin) {
    return {
        schema: 2,
        server: origin,
        serverKind: "remote",
        window: { bounds: null, maximized: false },
        local: { startAtLogin: false, keepRunning: false },
    };
}

export function parsePeSubsystem(bytes) {
    if (!bytes || bytes.length < 0x40) {
        return null;
    }
    if (bytes[0] !== 0x4d || bytes[1] !== 0x5a) {
        return null;
    }
    const peOffset = bytes.readUInt32LE(0x3c);
    if (peOffset + 24 + 70 > bytes.length) {
        return null;
    }
    if (bytes.readUInt32LE(peOffset) !== 0x00004550) {
        return null;
    }
    return bytes.readUInt16LE(peOffset + 24 + 68);
}

export function reportPageHtml(config) {
    const serialized = JSON.stringify(config).replace(/</g, "\\u003c");
    return `<!doctype html>
<html>
<head><meta charset="utf-8"><title>probe ${config.stage}</title></head>
<body>
<script>
(function () {
    var config = ${serialized};
    function direct(command, args) {
        try {
            var internals = window.__TAURI_INTERNALS__;
            if (!internals || typeof internals.invoke !== "function") {
                return Promise.resolve({ ok: false, error: "no_internals" });
            }
            return internals.invoke(command, args || {}).then(function (value) {
                return { ok: true, value: value };
            }, function (error) {
                return { ok: false, error: String(error && error.message ? error.message : error) };
            });
        } catch (error) {
            return Promise.resolve({ ok: false, error: String(error) });
        }
    }
    function collect() {
        var host = window.consoleHost;
        var hasHost = typeof host === "object" && host !== null;
        var report = {
            stage: config.stage,
            origin: location.origin,
            href: location.href,
            userAgent: navigator.userAgent,
            consoleHostType: typeof host,
            consoleHostKeys: hasHost ? Object.keys(host).sort() : [],
            consoleHostVersion: hasHost ? host.version : null
        };
        var support = hasHost && typeof host.isSupported === "function"
            ? host.isSupported().then(function (value) {
                return { ok: true, value: value };
            }, function (error) {
                return { ok: false, error: String(error && error.message ? error.message : error) };
            })
            : Promise.resolve({ ok: false, error: "missing" });
        return Promise.all([support, direct("desktop_get_server", {}), direct("console_host_is_supported", {})])
            .then(function (results) {
                report.isSupported = results[0];
                report.directDesktop = results[1];
                report.directConsole = results[2];
                return report;
            });
    }
    collect().then(function (report) {
        return fetch(location.origin + "/report", {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify(report)
        }).then(function (response) {
            return response.text().then(function () { return response.ok; });
        });
    }).then(function () {
        if (config.foreignUrl) {
            setTimeout(function () { location.assign(config.foreignUrl); }, 150);
        }
    });
})();
</script>
</body>
</html>
`;
}

function readBody(req) {
    return new Promise((resolve) => {
        const chunks = [];
        req.on("data", (chunk) => chunks.push(chunk));
        req.on("end", () => resolve(Buffer.concat(chunks).toString("utf8")));
    });
}

export async function startStubServer(role) {
    let peerOrigin = "";
    const reports = [];
    const requests = [];
    const server = createServer(async (req, res) => {
        const pathname = new URL(req.url, "http://127.0.0.1").pathname;
        if (req.method === "GET") {
            requests.push({
                role,
                path: req.url,
                host: req.headers.host ?? null,
                userAgent: req.headers["user-agent"] ?? null,
            });
        }
        if (req.method === "POST" && pathname === "/report") {
            const raw = await readBody(req);
            let body = null;
            try {
                body = JSON.parse(raw);
            } catch {
                body = { stage: "invalid-json", raw };
            }
            reports.push({
                role,
                at: Date.now(),
                host: req.headers.host ?? null,
                userAgent: req.headers["user-agent"] ?? null,
                body,
            });
            res.statusCode = 200;
            res.setHeader("content-type", "application/json");
            res.end('{"ok":true}');
            return;
        }
        if (pathname === "/healthz") {
            res.statusCode = 200;
            res.setHeader("content-type", "text/plain");
            res.end("ok");
            return;
        }
        if (pathname === "/admin/v1/ui-config") {
            res.statusCode = 200;
            res.setHeader("content-type", "application/json");
            res.end(JSON.stringify({
                product_name: "POP Harness",
                login_url: role === "A" && peerOrigin !== "" ? `${peerOrigin}/login` : "",
            }));
            return;
        }
        res.setHeader("content-type", "text/html; charset=utf-8");
        if (role === "A") {
            res.statusCode = 200;
            res.end(reportPageHtml({
                stage: "server-a",
                foreignUrl: peerOrigin === "" ? "" : `${peerOrigin}/login?stage=foreign`,
            }));
            return;
        }
        if (role === "B") {
            res.statusCode = 200;
            res.end(reportPageHtml({ stage: "server-b-foreign", foreignUrl: "" }));
            return;
        }
        res.statusCode = 404;
        res.end("not found");
    });
    await new Promise((resolve, reject) => {
        server.once("error", reject);
        server.listen(0, "127.0.0.1", resolve);
    });
    const address = server.address();
    const port = typeof address === "object" && address !== null ? address.port : 0;
    return {
        role,
        server,
        port,
        origin: `http://127.0.0.1:${port}`,
        reports,
        requests,
        setPeerOrigin(origin) {
            peerOrigin = origin;
        },
        async close() {
            if (typeof server.closeAllConnections === "function") {
                server.closeAllConnections();
            }
            await new Promise((resolve) => server.close(() => resolve()));
        },
    };
}

export function waitForExit(child, timeoutMs) {
    if (child.exitCode !== null || child.signalCode !== null) {
        return Promise.resolve(true);
    }
    return new Promise((resolve) => {
        let settled = false;
        const timer = setTimeout(() => {
            if (!settled) {
                settled = true;
                resolve(false);
            }
        }, timeoutMs);
        child.once("exit", () => {
            if (!settled) {
                settled = true;
                clearTimeout(timer);
                resolve(true);
            }
        });
    });
}

function signalTree(child, platform, signal) {
    if (child.pid === undefined) {
        return;
    }
    if (platform === "win") {
        spawnSync("taskkill", ["/PID", String(child.pid), "/T", "/F"], { stdio: "ignore" });
        return;
    }
    try {
        process.kill(-child.pid, signal);
        return;
    } catch {
        void 0;
    }
    try {
        child.kill(signal);
    } catch {
        void 0;
    }
}

export async function terminateApp(child, platform) {
    if (child.exitCode !== null || child.signalCode !== null) {
        return true;
    }
    signalTree(child, platform, "SIGTERM");
    if (await waitForExit(child, 8000)) {
        return true;
    }
    signalTree(child, platform, "SIGKILL");
    return waitForExit(child, 5000);
}

function launchApp(appBin, args, platform, outDir, label) {
    const stdoutPath = path.join(outDir, `${label}-stdout.log`);
    const stderrPath = path.join(outDir, `${label}-stderr.log`);
    const stdout = createWriteStream(stdoutPath);
    const stderr = createWriteStream(stderrPath);
    const env = { ...process.env };
    if (platform === "linux" && appBin.endsWith(".AppImage")) {
        env.APPIMAGE_EXTRACT_AND_RUN = "1";
    }
    const child = spawn(appBin, args, {
        cwd: outDir,
        env,
        stdio: ["ignore", "pipe", "pipe"],
        detached: platform !== "win",
        windowsHide: true,
    });
    child.stdout.pipe(stdout);
    child.stderr.pipe(stderr);
    child.on("error", (error) => {
        appendFileSync(path.join(outDir, `${label}-error.log`), `${error.message}\n`, "utf8");
    });
    return { child, stdoutPath, stderrPath };
}

async function waitForReport(stub, stage, timeoutMs, child) {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
        const found = stub.reports.find((entry) => entry.body?.stage === stage);
        if (found !== undefined) {
            return found;
        }
        if (child !== undefined && (child.exitCode !== null || child.signalCode !== null)) {
            throw new Error(`app exited before report ${stage} (code ${child.exitCode}, signal ${child.signalCode})`);
        }
        await delay(100);
    }
    throw new Error(`timed out waiting for report ${stage}`);
}

export function evaluateBootChecks({
    platform,
    firstRun,
    stubExited,
    initialReport,
    foreignReport,
    serverAOrigin,
    serverBOrigin,
    probeRequests,
    peSubsystem,
}) {
    const initial = initialReport ?? null;
    const foreign = foreignReport ?? null;
    const checks = {};
    checks.first_run = {
        pass: firstRun.alive === true && firstRun.exited === true,
        alive: firstRun.alive,
        exited: firstRun.exited,
        exitCode: firstRun.exitCode ?? null,
        signal: firstRun.signal ?? null,
    };
    checks.initial_bridge = {
        pass:
            initial !== null &&
            initial.origin === serverAOrigin &&
            initial.consoleHostType === "object" &&
            initial.consoleHostVersion === 2 &&
            initial.isSupported?.ok === true &&
            typeof initial.isSupported?.value === "boolean" &&
            typeof initial.userAgent === "string" &&
            /PopHarnessDesktop\/\d+\.\d+\.\d+ \(pop-harness\)/.test(initial.userAgent) &&
            initial.directDesktop?.ok === false,
        report: initial,
        serverOrigin: serverAOrigin,
    };
    checks.second_origin_isolation = {
        pass:
            foreign !== null &&
            foreign.origin === serverBOrigin &&
            foreign.consoleHostType === "undefined" &&
            foreign.directDesktop?.ok === false &&
            foreign.directConsole?.ok === false,
        report: foreign,
        foreignOrigin: serverBOrigin,
    };
    checks.stub_probe = {
        pass:
            Array.isArray(probeRequests?.a) &&
            probeRequests.a.some((entry) => entry.path === "/healthz") &&
            probeRequests.a.some((entry) => entry.path === "/admin/v1/ui-config") &&
            Array.isArray(probeRequests?.b) &&
            probeRequests.b.some((entry) => String(entry.path).startsWith("/login")),
        requests: probeRequests ?? null,
    };
    checks.no_console_window = {
        pass: platform !== "win" || peSubsystem === 2,
        applicable: platform === "win",
        peSubsystem: peSubsystem ?? null,
    };
    checks.process_exit = {
        pass: firstRun.exited === true && stubExited === true,
        firstRunExited: firstRun.exited === true,
        stubExited: stubExited === true,
    };
    const failed = Object.entries(checks).filter(([, value]) => value.pass !== true).map(([name]) => name);
    return { checks, failed };
}

export async function runBootCheck(options) {
    const { platform, appBin, outDir, firstRunMs, timeoutMs, keep } = options;
    mkdirSync(outDir, { recursive: true });
    const startedAt = new Date().toISOString();
    const logPath = path.join(outDir, "boot-check.log");
    function log(message) {
        const line = `${new Date().toISOString()} ${message}`;
        appendFileSync(logPath, `${line}\n`, "utf8");
        process.stdout.write(`${line}\n`);
    }
    log(`boot-check platform=${platform} app=${appBin}`);
    let peSubsystem = null;
    if (platform === "win") {
        peSubsystem = parsePeSubsystem(readFileSync(appBin));
        log(`pe-subsystem=${String(peSubsystem)}`);
    }
    const root = mkdtempSync(path.join(tmpdir(), "poph-boot-check-"));
    const firstRunUserData = path.join(root, "userdata-first-run");
    const stubUserData = path.join(root, "userdata-stub");
    const firstRunServerData = path.join(root, "serverdata-first-run");
    const stubServerData = path.join(root, "serverdata-stub");
    for (const dir of [firstRunUserData, stubUserData, firstRunServerData, stubServerData]) {
        mkdirSync(dir, { recursive: true, mode: 0o700 });
    }
    let serverA = null;
    let serverB = null;
    let firstRun = { alive: false, exited: false, exitCode: null, signal: null };
    let stubExited = false;
    let initialReport = null;
    let foreignReport = null;
    let runError = null;
    try {
        serverA = await startStubServer("A");
        serverB = await startStubServer("B");
        serverA.setPeerOrigin(serverB.origin);
        serverB.setPeerOrigin(serverA.origin);
        log(`stub A=${serverA.origin} B=${serverB.origin}`);
        const baseArgs = (userData, serverData) => [
            `--pop-user-data=${userData}`,
            `--pop-server-data=${serverData}`,
        ];
        const first = launchApp(appBin, baseArgs(firstRunUserData, firstRunServerData), platform, outDir, "first-run");
        log(`launch first-run pid=${String(first.child.pid)}`);
        await delay(firstRunMs);
        const alive = first.child.exitCode === null && first.child.signalCode === null;
        log(`first-run alive=${String(alive)}`);
        const exited = await terminateApp(first.child, platform);
        firstRun = {
            alive,
            exited,
            exitCode: first.child.exitCode,
            signal: first.child.signalCode,
        };
        writeFileSync(path.join(stubUserData, "settings.json"), `${JSON.stringify(settingsFor(serverA.origin), null, 2)}\n`, "utf8");
        const stub = launchApp(appBin, baseArgs(stubUserData, stubServerData), platform, outDir, "stub");
        log(`launch stub pid=${String(stub.child.pid)}`);
        try {
            const initialEntry = await waitForReport(serverA, "server-a", timeoutMs, stub.child);
            initialReport = initialEntry.body;
            log(`report server-a origin=${String(initialReport.origin)} consoleHostVersion=${String(initialReport.consoleHostVersion)}`);
            const foreignEntry = await waitForReport(serverB, "server-b-foreign", timeoutMs, stub.child);
            foreignReport = foreignEntry.body;
            log(`report server-b-foreign origin=${String(foreignReport.origin)} consoleHostType=${String(foreignReport.consoleHostType)}`);
        } catch (error) {
            runError = error;
            log(`stub run error: ${error instanceof Error ? error.message : String(error)}`);
        }
        stubExited = await terminateApp(stub.child, platform);
        log(`stub exited=${String(stubExited)}`);
    } catch (error) {
        runError = error;
        log(`boot-check error: ${error instanceof Error ? error.stack ?? error.message : String(error)}`);
    } finally {
        if (serverA !== null) {
            await serverA.close();
        }
        if (serverB !== null) {
            await serverB.close();
        }
        if (!keep) {
            rmSync(root, { recursive: true, force: true });
        }
    }
    const evaluated = evaluateBootChecks({
        platform,
        firstRun,
        stubExited,
        initialReport,
        foreignReport,
        serverAOrigin: serverA === null ? "" : serverA.origin,
        serverBOrigin: serverB === null ? "" : serverB.origin,
        probeRequests: {
            a: serverA === null ? [] : serverA.requests,
            b: serverB === null ? [] : serverB.requests,
        },
        peSubsystem,
    });
    if (runError !== null) {
        evaluated.checks.run_error = {
            pass: false,
            error: runError instanceof Error ? runError.message : String(runError),
        };
        evaluated.failed = Object.entries(evaluated.checks)
            .filter(([, value]) => value.pass !== true)
            .map(([name]) => name);
    }
    for (const [name, value] of Object.entries(evaluated.checks)) {
        log(`BOOT-CHECK ${name} ${value.pass === true ? "PASS" : "FAIL"}`);
    }
    const summary = {
        schema: 1,
        platform,
        appBin,
        startedAt,
        finishedAt: new Date().toISOString(),
        checks: evaluated.checks,
        failed: evaluated.failed,
        reports: {
            a: serverA === null ? [] : serverA.reports,
            b: serverB === null ? [] : serverB.reports,
        },
        requests: {
            a: serverA === null ? [] : serverA.requests,
            b: serverB === null ? [] : serverB.requests,
        },
    };
    writeFileSync(path.join(outDir, "boot-report.json"), `${JSON.stringify(summary, null, 2)}\n`, "utf8");
    log(`BOOT-CHECK-RESULT ${evaluated.failed.length === 0 ? "PASS" : "FAIL"}`);
    return evaluated.failed.length === 0 ? 0 : 1;
}

async function main(argv) {
    const options = resolveOptions(argv, process.platform);
    return runBootCheck(options);
}

const invokedPath = process.argv[1] === undefined ? null : path.resolve(process.argv[1]);
if (invokedPath !== null && invokedPath === fileURLToPath(import.meta.url)) {
    main(process.argv.slice(2))
        .then((code) => {
            process.exitCode = code;
        })
        .catch((error) => {
            process.stderr.write(`boot-check: ${error instanceof Error ? error.stack ?? error.message : String(error)}\n`);
            process.exitCode = 1;
        });
}
