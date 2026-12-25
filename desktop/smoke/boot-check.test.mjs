import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";

import {
    evaluateBootChecks,
    parseArgs,
    parsePeSubsystem,
    reportPageHtml,
    resolveAppBinary,
    resolveOptions,
    settingsFor,
    startStubServer,
} from "./boot-check.mjs";

function sampleReport(stage, origin, overrides = {}) {
    return {
        stage,
        origin,
        href: `${origin}/`,
        userAgent: "Mozilla/5.0 PopHarnessDesktop/0.5.0 (pop-harness)",
        consoleHostType: stage === "server-a" ? "object" : "undefined",
        consoleHostKeys: stage === "server-a" ? ["isSupported", "localSession", "notify", "onActivate", "version"] : [],
        consoleHostVersion: stage === "server-a" ? 2 : null,
        isSupported: stage === "server-a" ? { ok: true, value: false } : { ok: false, error: "missing" },
        directDesktop: { ok: false, error: "Command desktop_get_server not allowed by ACL" },
        directConsole: stage === "server-a" ? { ok: true, value: false } : { ok: false, error: "Untrusted IPC sender" },
        ...overrides,
    };
}

test("parseArgs accepts options and the keep flag", () => {
    const parsed = parseArgs(["--app-bin", "/tmp/app", "--out", "out", "--platform", "mac", "--first-run-ms", "1500", "--keep"]);
    assert.equal(parsed["app-bin"], "/tmp/app");
    assert.equal(parsed.out, "out");
    assert.equal(parsed.platform, "mac");
    assert.equal(parsed["first-run-ms"], "1500");
    assert.equal(parsed.keep, true);
    assert.throws(() => parseArgs(["--app-bin"]), /missing value/);
    assert.throws(() => parseArgs(["--unknown", "value"]), /unknown option/);
    assert.throws(() => parseArgs(["positional"]), /unexpected argument/);
});

test("resolveOptions derives the platform and rejects invalid values", () => {
    const root = mkdtempSync(path.join(tmpdir(), "boot-check-options-"));
    try {
        const binary = path.join(root, "pop-harness");
        writeFileSync(binary, "binary");
        const options = resolveOptions(["--app-bin", binary, "--out", "out"], "darwin", root);
        assert.equal(options.platform, "mac");
        assert.equal(options.appBin, binary);
        assert.equal(options.outDir, path.join(root, "out"));
        assert.equal(options.firstRunMs, 4000);
        assert.equal(options.timeoutMs, 90000);
        assert.equal(options.keep, false);
        assert.throws(() => resolveOptions(["--app-bin", binary, "--out", "out", "--platform", "plan9"], "linux", root), /unknown platform/);
        assert.throws(() => resolveOptions(["--app-bin", binary, "--out", "out", "--timeout-ms", "0"], "linux", root), /invalid timeout-ms/);
        assert.throws(() => resolveOptions(["--app-bin", path.join(root, "missing"), "--out", "out"], "linux", root), /app binary not found/);
    } finally {
        rmSync(root, { recursive: true, force: true });
    }
});

test("resolveAppBinary reads a macOS app bundle executable", () => {
    const root = mkdtempSync(path.join(tmpdir(), "boot-check-bundle-"));
    try {
        const app = path.join(root, "POP Harness.app");
        mkdirSync(path.join(app, "Contents", "MacOS"), { recursive: true });
        writeFileSync(
            path.join(app, "Contents", "Info.plist"),
            "<plist><dict><key>CFBundleExecutable</key><string>pop-harness</string></dict></plist>\n",
        );
        const binary = path.join(app, "Contents", "MacOS", "pop-harness");
        writeFileSync(binary, "binary");
        assert.equal(resolveAppBinary(app, "mac"), binary);
        assert.throws(() => resolveAppBinary(app, "linux"), /must be a file/);
    } finally {
        rmSync(root, { recursive: true, force: true });
    }
});

test("settingsFor writes a schema 2 remote server settings file", () => {
    const settings = settingsFor("http://127.0.0.1:4321");
    assert.deepEqual(settings, {
        schema: 2,
        server: "http://127.0.0.1:4321",
        serverKind: "remote",
        window: { bounds: null, maximized: false },
        local: { startAtLogin: false, keepRunning: false },
    });
});

test("parsePeSubsystem reads the Windows GUI subsystem", () => {
    const bytes = Buffer.alloc(256);
    bytes[0] = 0x4d;
    bytes[1] = 0x5a;
    bytes.writeUInt32LE(0x80, 0x3c);
    bytes.writeUInt32LE(0x00004550, 0x80);
    bytes.writeUInt16LE(2, 0x80 + 24 + 68);
    assert.equal(parsePeSubsystem(bytes), 2);
    bytes.writeUInt16LE(3, 0x80 + 24 + 68);
    assert.equal(parsePeSubsystem(bytes), 3);
    assert.equal(parsePeSubsystem(Buffer.from("not-a-pe")), null);
    assert.equal(parsePeSubsystem(Buffer.alloc(16)), null);
});

test("reportPageHtml reports consoleHost and the foreign origin refusal", () => {
    const html = reportPageHtml({ stage: "server-a", foreignUrl: "http://127.0.0.1:9/login?stage=foreign" });
    assert.match(html, /window\.consoleHost/);
    assert.match(html, /isSupported/);
    assert.match(html, /desktop_get_server/);
    assert.match(html, /console_host_is_supported/);
    assert.match(html, /\/report/);
    assert.match(html, /server-a/);
    assert.match(html, /location\.origin/);
    assert.match(html, /navigator\.userAgent/);
});

test("stub server answers the probe, serves the reporting page and records reports", async () => {
    const serverA = await startStubServer("A");
    const serverB = await startStubServer("B");
    serverA.setPeerOrigin(serverB.origin);
    serverB.setPeerOrigin(serverA.origin);
    try {
        const health = await fetch(`${serverA.origin}/healthz`);
        assert.equal(health.status, 200);
        assert.equal(await health.text(), "ok");
        const config = await fetch(`${serverA.origin}/admin/v1/ui-config`);
        assert.equal(config.status, 200);
        const parsed = await config.json();
        assert.equal(parsed.product_name, "POP Harness");
        assert.equal(parsed.login_url, `${serverB.origin}/login`);
        const page = await fetch(`${serverA.origin}/`);
        const html = await page.text();
        assert.match(html, /server-a/);
        assert.match(html, new RegExp(serverB.origin.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
        const report = await fetch(`${serverA.origin}/report`, {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify(sampleReport("server-a", serverA.origin)),
        });
        assert.equal(report.status, 200);
        assert.equal(serverA.reports.length, 1);
        assert.equal(serverA.reports[0].body.stage, "server-a");
        assert.ok(serverA.requests.some((entry) => entry.path === "/healthz"));
        assert.ok(serverA.requests.some((entry) => entry.path === "/admin/v1/ui-config"));
        assert.ok(serverA.requests.some((entry) => entry.path === "/"));
    } finally {
        await serverA.close();
        await serverB.close();
    }
});

test("evaluateBootChecks passes valid reports and fails isolation and bridge regressions", () => {
    const a = "http://127.0.0.1:41001";
    const b = "http://127.0.0.1:41002";
    const base = {
        platform: "win",
        firstRun: { alive: true, exited: true, exitCode: 0, signal: null },
        stubExited: true,
        initialReport: sampleReport("server-a", a),
        foreignReport: sampleReport("server-b-foreign", b),
        serverAOrigin: a,
        serverBOrigin: b,
        probeRequests: {
            a: [{ path: "/healthz" }, { path: "/admin/v1/ui-config" }, { path: "/" }],
            b: [{ path: "/login?stage=foreign" }, { path: "/report" }],
        },
        peSubsystem: 2,
    };
    const good = evaluateBootChecks(base);
    assert.deepEqual(good.failed, []);
    const leaked = evaluateBootChecks({
        ...base,
        foreignReport: sampleReport("server-b-foreign", b, { consoleHostType: "object", consoleHostVersion: 2 }),
    });
    assert.ok(leaked.failed.includes("second_origin_isolation"));
    const bridge = evaluateBootChecks({
        ...base,
        initialReport: sampleReport("server-a", a, { directDesktop: { ok: true, value: null } }),
    });
    assert.ok(bridge.failed.includes("initial_bridge"));
    const version = evaluateBootChecks({
        ...base,
        initialReport: sampleReport("server-a", a, { consoleHostVersion: 1 }),
    });
    assert.ok(version.failed.includes("initial_bridge"));
    const consoleWindow = evaluateBootChecks({ ...base, peSubsystem: 3 });
    assert.ok(consoleWindow.failed.includes("no_console_window"));
    const noExit = evaluateBootChecks({ ...base, stubExited: false });
    assert.ok(noExit.failed.includes("process_exit"));
    const noProbe = evaluateBootChecks({ ...base, probeRequests: { a: [], b: [] } });
    assert.ok(noProbe.failed.includes("stub_probe"));
});
