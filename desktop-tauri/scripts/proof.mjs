import { spawn, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import {
    appendFileSync,
    createWriteStream,
    existsSync,
    mkdirSync,
    mkdtempSync,
    writeFileSync,
} from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import path from "node:path";
import process from "node:process";
import { setTimeout as delay } from "node:timers/promises";

const LOCAL_ORIGINS = {
    mac: "tauri://localhost",
    linux: "tauri://localhost",
    win: "http://tauri.localhost",
};

function parseArgs(argv) {
    const options = {};
    for (let index = 0; index < argv.length; index += 1) {
        const token = argv[index];
        if (!token.startsWith("--")) {
            throw new Error(`unexpected argument: ${token}`);
        }
        const value = argv[index + 1];
        if (value === undefined || value.startsWith("--")) {
            throw new Error(`missing value for ${token}`);
        }
        options[token.slice(2)] = value;
        index += 1;
    }
    return options;
}

const options = parseArgs(process.argv.slice(2));
for (const name of ["platform", "app-bin", "out"]) {
    if (typeof options[name] !== "string" || options[name] === "") {
        throw new Error(`missing option --${name}`);
    }
}
const platform = options.platform;
if (!Object.hasOwn(LOCAL_ORIGINS, platform)) {
    throw new Error(`unknown platform: ${platform}`);
}
const appBin = path.resolve(options["app-bin"]);
const outDir = path.resolve(options.out);
const nonLocalHost = typeof options["non-local-host"] === "string" ? options["non-local-host"] : null;
const productDir = typeof options["product-dir"] === "string" ? path.resolve(options["product-dir"]) : null;
mkdirSync(outDir, { recursive: true });

const logLines = [];
const proofLog = path.join(outDir, "proof.log");
function log(message) {
    const line = `${new Date().toISOString()} ${message}`;
    logLines.push(line);
    appendFileSync(proofLog, `${line}\n`, "utf8");
    process.stdout.write(`${line}\n`);
}

const checks = {};
const reports = [];
const requests = [];
const reportWaiters = [];
let aPhase = "initial";
const nonce = randomBytes(12).toString("hex");

function recordReport(server, body, req) {
    const entry = {
        server,
        at: Date.now(),
        cookieHeader: req.headers.cookie ?? null,
        host: req.headers.host ?? null,
        body,
    };
    reports.push(entry);
    log(`report server=${server} stage=${String(body?.stage)} origin=${String(body?.origin)}`);
    for (const waiter of reportWaiters.slice()) {
        if (waiter.predicate(entry)) {
            reportWaiters.splice(reportWaiters.indexOf(waiter), 1);
            waiter.resolve(entry);
        }
    }
}

function waitForReport(stage, timeoutMs) {
    const existing = reports.find((entry) => entry.body?.stage === stage);
    if (existing) {
        return Promise.resolve(existing);
    }
    return new Promise((resolve, reject) => {
        const waiter = {
            predicate: (entry) => entry.body?.stage === stage,
            resolve: (entry) => {
                clearTimeout(timer);
                resolve(entry);
            },
        };
        const timer = setTimeout(() => {
            const index = reportWaiters.indexOf(waiter);
            if (index !== -1) {
                reportWaiters.splice(index, 1);
            }
            reject(new Error(`timed out waiting for report stage ${stage}`));
        }, timeoutMs);
        reportWaiters.push(waiter);
    });
}

function htmlPage(config) {
    const serialized = JSON.stringify(config).replace(/</g, "\\u003c");
    return `<!doctype html>
<html>
<head><meta charset="utf-8"><title>probe ${config.stage}</title></head>
<body>
<script>
(function () {
    var config = ${serialized};
    function post(body) {
        return fetch(location.origin + "/report", {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify(body)
        }).then(function (response) {
            return response.text().then(function () { return response.ok; });
        });
    }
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
    function quit() {
        direct("proof_quit", {}).catch(function () {});
    }
    function collect() {
        var host = window.consoleHost;
        var hasHost = typeof host === "object" && host !== null;
        var report = {
            stage: config.stage,
            origin: location.origin,
            href: location.href,
            userAgent: navigator.userAgent,
            cookie: document.cookie,
            desktopType: typeof window.desktop,
            consoleHostType: typeof host,
            consoleHostKeys: hasHost ? Object.keys(host).sort() : [],
            consoleHostVersion: hasHost ? host.version : null,
            requireType: typeof window.require,
            processType: typeof window.process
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
        if (config.stage === "server-a") {
            post(report).then(function () {
                setTimeout(function () { location.assign(config.foreignUrl); }, 150);
            });
        } else if (config.stage === "server-b-foreign") {
            post(report).then(function () {
                setTimeout(function () { location.assign(config.switchUrl); }, 150);
            });
        } else if (config.stage === "server-b-switched") {
            post(report).then(function () { setTimeout(quit, 150); });
        } else if (config.stage === "server-a-relaunch" || config.stage === "server-a-nonlocal") {
            post(report).then(function () { setTimeout(quit, 150); });
        } else if (config.stage === "switch-request") {
            post(report).then(function () {
                direct("proof_switch_server", { origin: config.targetOrigin }).then(function (result) {
                    if (!result.ok) {
                        post({
                            stage: "switch-error",
                            origin: location.origin,
                            error: result.error
                        });
                    }
                });
            });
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

async function startStubServer(role) {
    let serverBOrigin = "";
    let serverAOrigin = "";
    const server = createServer(async (req, res) => {
        const pathname = new URL(req.url, "http://127.0.0.1").pathname;
        if (req.method === "POST" && pathname === "/report") {
            const raw = await readBody(req);
            let body = null;
            try {
                body = JSON.parse(raw);
            } catch {
                body = { stage: "invalid-json", raw };
            }
            recordReport(role, body, req);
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
                product_name: "POP Harness (Tauri)",
                login_url: role === "A" ? `${serverBOrigin}/login` : "",
            }));
            return;
        }
        if (req.method === "GET") {
            const entry = {
                server: role,
                phase: aPhase,
                path: req.url,
                host: req.headers.host ?? null,
                cookie: req.headers.cookie ?? null,
                userAgent: req.headers["user-agent"] ?? null,
            };
            requests.push(entry);
            log(`request server=${role} phase=${aPhase} path=${entry.path} cookie=${entry.cookie ?? "none"}`);
        }
        if (role === "A") {
            if (pathname === "/stage/switch") {
                res.statusCode = 200;
                res.setHeader("content-type", "text/html; charset=utf-8");
                res.end(htmlPage({ stage: "switch-request", targetOrigin: serverBOrigin }));
                return;
            }
            res.setHeader("content-type", "text/html; charset=utf-8");
            if (aPhase === "initial") {
                res.statusCode = 200;
                res.setHeader("set-cookie", `poph_probe=${nonce}; Path=/; Max-Age=3600; SameSite=Lax`);
                res.end(htmlPage({ stage: "server-a", foreignUrl: `${serverBOrigin}/login?stage=foreign` }));
                return;
            }
            if (aPhase === "relaunch") {
                res.statusCode = 200;
                res.end(htmlPage({ stage: "server-a-relaunch" }));
                return;
            }
            res.statusCode = 200;
            res.end(htmlPage({ stage: "server-a-nonlocal" }));
            return;
        }
        if (role === "B") {
            res.setHeader("content-type", "text/html; charset=utf-8");
            res.statusCode = 200;
            if (pathname.startsWith("/login")) {
                res.end(htmlPage({
                    stage: "server-b-foreign",
                    switchUrl: `${serverAOrigin}/stage/switch`,
                }));
                return;
            }
            res.end(htmlPage({ stage: "server-b-switched" }));
            return;
        }
        res.statusCode = 404;
        res.end("not found");
    });
    await new Promise((resolve, reject) => {
        server.once("error", reject);
        server.listen(0, "127.0.0.1", resolve);
    });
    const port = server.address().port;
    return {
        server,
        port,
        origin: `http://127.0.0.1:${port}`,
        setPeerOrigins(aOrigin, bOrigin) {
            serverAOrigin = aOrigin;
            serverBOrigin = bOrigin;
        },
        close() {
            if (typeof server.closeAllConnections === "function") {
                server.closeAllConnections();
            }
            return new Promise((resolve) => server.close(() => resolve()));
        },
    };
}

function waitForExit(child, timeoutMs) {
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

async function terminate(child) {
    if (child.exitCode !== null || child.signalCode !== null) {
        return;
    }
    if (platform === "win") {
        spawnSync("taskkill", ["/PID", String(child.pid), "/T"], { stdio: "ignore" });
    } else {
        try {
            child.kill("SIGTERM");
        } catch {
            void 0;
        }
    }
    if (await waitForExit(child, 8000)) {
        return;
    }
    if (platform === "win") {
        spawnSync("taskkill", ["/F", "/T", "/PID", String(child.pid)], { stdio: "ignore" });
    } else {
        try {
            child.kill("SIGKILL");
        } catch {
            void 0;
        }
    }
    await waitForExit(child, 5000);
}

function writeSettings(userData, origin) {
    const settings = {
        schema: 2,
        server: origin,
        serverKind: "remote",
        window: { bounds: null, maximized: false },
        local: { startAtLogin: false, keepRunning: false },
    };
    writeFileSync(path.join(userData, "settings.json"), `${JSON.stringify(settings, null, 2)}\n`, "utf8");
}

function launchApp(label, args, extraEnv) {
    const stdoutPath = path.join(outDir, `${label}-stdout.log`);
    const stderrPath = path.join(outDir, `${label}-stderr.log`);
    const stdout = createWriteStream(stdoutPath);
    const stderr = createWriteStream(stderrPath);
    const env = { ...process.env, POPH_PROOF_HOOKS: "1", ...(extraEnv ?? {}) };
    const child = spawn(appBin, args, {
        cwd: outDir,
        env,
        stdio: ["ignore", "pipe", "pipe"],
        windowsHide: false,
    });
    child.stdout.pipe(stdout);
    child.stderr.pipe(stderr);
    log(`launch ${label} pid=${child.pid} args=${args.map((arg) => (arg.includes("?") ? arg.split("?")[0] : arg)).join(" ")}`);
    child.on("error", (error) => log(`launch ${label} error=${error.message}`));
    return { child, stdoutPath, stderrPath };
}

const root = mkdtempSync(path.join(tmpdir(), "uni01-proof-"));
const initialUserData = path.join(root, "userdata-initial");
const localUserData = path.join(root, "userdata-local");
const nonLocalUserData = path.join(root, "userdata-nonlocal");
const serverData = path.join(root, "serverdata");
for (const dir of [initialUserData, localUserData, nonLocalUserData, serverData]) {
    mkdirSync(dir, { recursive: true });
}

const runArgs = (userData) => {
    const args = [
        `--pop-user-data=${userData}`,
        `--pop-server-data=${serverData}`,
        "--pop-proof-hooks",
    ];
    if (productDir !== null) {
        args.push(`--pop-product=${productDir}`);
    }
    return args;
};

const serverA = await startStubServer("A");
const serverB = await startStubServer("B");
serverA.setPeerOrigins(serverA.origin, serverB.origin);
serverB.setPeerOrigins(serverA.origin, serverB.origin);
log(`servers A=${serverA.origin} B=${serverB.origin} app=${appBin} platform=${platform}`);

let localServers = null;
try {
    writeSettings(initialUserData, serverA.origin);
    aPhase = "initial";
    const first = launchApp("initial", runArgs(initialUserData), {});
    const reportInitial = await waitForReport("server-a", 45000);
    const reportForeign = await waitForReport("server-b-foreign", 45000);
    const reportSwitched = await waitForReport("server-b-switched", 60000);
    const exitedInitial = await waitForExit(first.child, 15000);
    if (!exitedInitial) {
        log("initial run did not exit after proof_quit; terminating");
        await terminate(first.child);
    }
    checks.graceful_quit_initial = { pass: exitedInitial };

    checks.initial_bridge = {
        pass:
            reportInitial.body.origin === serverA.origin &&
            reportInitial.body.consoleHostType === "object" &&
            reportInitial.body.consoleHostVersion === 2 &&
            reportInitial.body.isSupported?.ok === true &&
            typeof reportInitial.body.isSupported?.value === "boolean" &&
            typeof reportInitial.body.userAgent === "string" &&
            reportInitial.body.userAgent.length > 0 &&
            reportInitial.body.desktopType === "undefined" &&
            reportInitial.body.directDesktop?.ok === false,
        report: reportInitial.body,
        serverOrigin: serverA.origin,
    };
    checks.second_origin_isolation = {
        pass:
            reportForeign.body.origin === serverB.origin &&
            reportForeign.body.consoleHostType === "undefined" &&
            reportForeign.body.desktopType === "undefined" &&
            reportForeign.body.directDesktop?.ok === false &&
            reportForeign.body.directConsole?.ok === false,
        report: reportForeign.body,
        foreignOrigin: serverB.origin,
    };
    checks.bridge_recreate = {
        pass:
            reportSwitched.body.origin === serverB.origin &&
            reportSwitched.body.consoleHostType === "object" &&
            reportSwitched.body.consoleHostVersion === 2 &&
            reportSwitched.body.isSupported?.ok === true &&
            reportSwitched.body.desktopType === "undefined" &&
            reportSwitched.body.directDesktop?.ok === false,
        report: reportSwitched.body,
        switchedOrigin: serverB.origin,
    };

    writeSettings(initialUserData, serverA.origin);
    aPhase = "relaunch";
    const relaunch = launchApp("relaunch", runArgs(initialUserData), {});
    const reportRelaunch = await waitForReport("server-a-relaunch", 45000);
    const exitedRelaunch = await waitForExit(relaunch.child, 15000);
    if (!exitedRelaunch) {
        log("relaunch run did not exit after proof_quit; terminating");
        await terminate(relaunch.child);
    }
    const relaunchPageRequest = requests.find(
        (entry) => entry.server === "A" && entry.phase === "relaunch" && entry.path === "/",
    );
    const cookieHeader = relaunchPageRequest?.cookie ?? "";
    const pageCookie = String(reportRelaunch.body.cookie ?? "");
    checks.cookie_relaunch = {
        pass:
            cookieHeader.includes(`poph_probe=${nonce}`) &&
            pageCookie.includes(`poph_probe=${nonce}`) &&
            reportRelaunch.body.consoleHostVersion === 2,
        nonce,
        serverCookieHeader: cookieHeader,
        pageCookie,
        request: relaunchPageRequest ?? null,
        report: reportRelaunch.body,
    };

    const localOrigin = LOCAL_ORIGINS[platform];
    const okPorts = [];
    const failPorts = [];
    const okRequests = [];
    const failRequests = [];
    function localStub(list, role) {
        const server = createServer((req, res) => {
            const pathname = new URL(req.url, "http://127.0.0.1").pathname;
            list.push({ role, method: req.method, path: pathname, host: req.headers.host ?? null });
            if (pathname === "/healthz") {
                res.statusCode = 200;
                res.setHeader("content-type", "text/plain");
                res.end("ok");
                return;
            }
            if (pathname === "/admin/v1/ui-config") {
                res.statusCode = 200;
                res.setHeader("content-type", "application/json");
                res.end(JSON.stringify({ product_name: "POP Harness (Tauri)", login_url: "" }));
                return;
            }
            res.statusCode = 200;
            res.end("ok");
        });
        return new Promise((resolve, reject) => {
            server.once("error", reject);
            server.listen(0, "127.0.0.1", () => {
                const port = server.address().port;
                if (role === "ok") {
                    okPorts.push(port);
                } else {
                    failPorts.push(port);
                }
                resolve({ server, port });
            });
        });
    }
    const okServer = await localStub(okRequests, "ok");
    const failServer = await localStub(failRequests, "fail");
    localServers = [okServer.server, failServer.server];
    const localUrl = `${localOrigin}/probe-local.html?expected=${localOrigin}&ok=${okServer.port}&fail=${failServer.port}`;
    const localRun = launchApp(
        "local",
        [...runArgs(localUserData), `--url=${localUrl}`],
        platform === "linux" ? { APPIMAGE_EXTRACT_AND_RUN: "1" } : {},
    );
    const deadline = Date.now() + 25000;
    while (Date.now() < deadline && !okRequests.some((entry) => entry.path === "/healthz")) {
        await delay(200);
    }
    await delay(500);
    await terminate(localRun.child);
    checks.local_origin = {
        pass:
            okRequests.some((entry) => entry.path === "/healthz") &&
            okRequests.some((entry) => entry.path === "/admin/v1/ui-config") &&
            failRequests.length === 0,
        expectedOrigin: localOrigin,
        okRequests,
        failRequests,
    };

    if (platform === "mac" && nonLocalHost !== null) {
        const nonLocalOrigin = `http://${nonLocalHost}:${serverA.port}`;
        writeSettings(nonLocalUserData, nonLocalOrigin);
        aPhase = "nonlocal";
        const nonLocalRun = launchApp("nonlocal", runArgs(nonLocalUserData), {});
        let reportNonLocal = null;
        try {
            reportNonLocal = await waitForReport("server-a-nonlocal", 45000);
        } catch (error) {
            log(`nonlocal report failed: ${error.message}`);
        }
        const exitedNonLocal = await waitForExit(nonLocalRun.child, 10000);
        if (!exitedNonLocal) {
            await terminate(nonLocalRun.child);
        }
        checks.mac_nonlocal_http = {
            pass:
                reportNonLocal !== null &&
                reportNonLocal.body.origin === nonLocalOrigin &&
                reportNonLocal.body.consoleHostType === "object" &&
                reportNonLocal.body.consoleHostVersion === 2 &&
                reportNonLocal.body.isSupported?.ok === true,
            nonLocalOrigin,
            report: reportNonLocal?.body ?? null,
        };
    } else if (platform === "mac") {
        checks.mac_nonlocal_http = { pass: false, reason: "missing --non-local-host" };
    }
} catch (error) {
    log(`proof run error: ${error instanceof Error ? error.stack : String(error)}`);
    checks.run_error = { pass: false, error: error instanceof Error ? error.message : String(error) };
} finally {
    await serverA.close();
    await serverB.close();
    if (localServers !== null) {
        for (const server of localServers) {
            if (typeof server.closeAllConnections === "function") {
                server.closeAllConnections();
            }
            await new Promise((resolve) => server.close(() => resolve()));
        }
    }
}

const failed = Object.entries(checks).filter(([, value]) => value.pass !== true);
for (const [name, value] of Object.entries(checks)) {
    log(`UNI01-PROOF ${name} ${value.pass ? "PASS" : "FAIL"}`);
}
const summary = {
    schema: 1,
    platform,
    appBin,
    startedAt: new Date().toISOString(),
    checks,
    reports,
    requests,
    failed: failed.map(([name]) => name),
};
writeFileSync(path.join(outDir, "proof.json"), `${JSON.stringify(summary, null, 2)}\n`, "utf8");
process.stdout.write(`proof summary written to ${path.join(outDir, "proof.json")}\n`);
process.stdout.write(`UNI01-PROOF-RESULT ${failed.length === 0 ? "PASS" : "FAIL"}\n`);
process.exitCode = failed.length === 0 ? 0 : 1;
