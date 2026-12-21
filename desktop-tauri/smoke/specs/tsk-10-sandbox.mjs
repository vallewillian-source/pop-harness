import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import {
    connectToServer,
    expectConsoleLogin,
    quitSession,
    waitForConnectPage,
} from "../lib/flow.mjs";
import { processStatus, processTree } from "../lib/harness.mjs";

export default {
    id: "TSK-10",
    title: "TSK-10 renderers run sandboxed, permissions, UA suffix and local CSP",
    serverProfile: "prompt",
    async run(ctx) {
        ctx.current.limitations = [
            "WebKitGTK web-process sandbox is enabled with WEBKIT_FORCE_SANDBOX=1 and is not enabled by default in the app (accepted gap).",
            "WebKitGTK cookies are stored in plain text under the private webview data directory (accepted gap).",
            "The native GTK file chooser is suppressed under WebDriver automation (TAU-02 finding); upload is covered by the live checks.",
            "WebKitGTK 2.54 does not raise permission-request for Notification.requestPermission (denied on the plain-HTTP loopback origin) or for getUserMedia (audio granted by the engine); geolocation is denied by the handler and clipboard write is blocked on local pages and allowed on the server origin. The media and notification deny in decide_permission is covered by core unit tests only.",
        ];
        const entry = await ctx.open("prompt", {
            scenario: "tsk-10",
            envOverrides: { WEBKIT_FORCE_SANDBOX: "1" },
        });
        try {
            const { page, session } = entry;
            await waitForConnectPage(page);
            const header = await page.call(
                "fetch(location.href).then(function(response) { return { status: response.status, csp: response.headers.get('content-security-policy') }; })",
            );
            assert.equal(header.status, 200);
            assert.equal(typeof header.csp, "string");
            assert.match(header.csp, /default-src 'self'/);
            assert.match(header.csp, /script-src 'self'/);
            assert.match(header.csp, /connect-src 'self' ipc:/);
            const violationsSetup = await page.evalPlain(
                "window.__smokeCspViolations = []; document.addEventListener('securitypolicyviolation', function(event) { window.__smokeCspViolations.push(event.violatedDirective); }); var script = document.createElement('script'); script.textContent = 'window.__smokeInlineScript = 1;'; document.head.appendChild(script); return true;",
            );
            assert.equal(violationsSetup, true);
            await page.call(
                "fetch('http://127.0.0.1:9/smoke-csp').then(function() { return 'allowed'; }, function() { return 'blocked'; })",
            );
            await delay(250);
            const inline = await page.evalPlain("return window.__smokeInlineScript === undefined;");
            assert.equal(inline, true);
            const violations = await page.evalPlain("return window.__smokeCspViolations.slice();");
            assert.ok(
                violations.some((item) => String(item).startsWith("script-src")),
                `no script-src CSP violation recorded: ${JSON.stringify(violations)}`,
            );
            assert.ok(
                violations.some((item) => String(item).startsWith("connect-src")),
                `no connect-src CSP violation recorded: ${JSON.stringify(violations)}`,
            );
            assert.equal(await page.count({ role: "heading", name: "Sign in to the Console", exact: true }), 0);
            const localClipboardWrite = await page.call(
                "navigator.clipboard && navigator.clipboard.writeText ? navigator.clipboard.writeText('local-clipboard').then(function() { return 'ok'; }, function(error) { return 'denied:' + (error && error.name); }) : 'unavailable'",
                [],
                10000,
            );

            await connectToServer(page, ctx.serverOrigin, ctx.serverHost);
            await expectConsoleLogin(page);
            const userAgent = await page.evalPlain("return navigator.userAgent;");
            assert.match(userAgent, /PopHarnessDesktop\/\S+ \(pop-harness\)$/);
            const notifications = await page.call("Notification.requestPermission()", [], 15000);
            const clipboardWrite = await page.call(
                "navigator.clipboard && navigator.clipboard.writeText ? navigator.clipboard.writeText('smoke-clipboard').then(function() { return 'ok'; }, function(error) { return 'denied:' + (error && error.name) + ':' + String(error && error.message); }) : 'unavailable'",
                [],
                15000,
            );
            const clipboardRead = await page.call(
                "navigator.clipboard && navigator.clipboard.readText ? navigator.clipboard.readText().then(function(value) { return 'ok:' + value; }, function(error) { return 'denied:' + (error && error.name) + ':' + String(error && error.message); }) : 'unavailable'",
                [],
                15000,
            );
            const geolocation = await page.call(
                "new Promise(function(resolve) { if (!navigator.geolocation) { resolve('unavailable'); return; } navigator.geolocation.getCurrentPosition(function(position) { resolve('granted:' + (position && position.coords ? position.coords.latitude : 'no-position')); }, function(error) { resolve('denied:' + error.code + ':' + error.message); }); })",
                [],
                15000,
            );
            const media = await page.call(
                "navigator.mediaDevices && navigator.mediaDevices.getUserMedia ? navigator.mediaDevices.getUserMedia({ audio: true }).then(function(stream) { return 'granted:' + stream.getTracks().map(function(track) { return track.kind + ':' + track.readyState; }).join(','); }, function(error) { return 'denied:' + (error && error.name); }) : 'unavailable'",
                [],
                15000,
            );

            const pid = session.pid ?? (await session.waitForPid());
            assert.ok(pid !== null && pid !== undefined);
            const tree = processTree(pid);
            const webProcesses = tree.filter((entry) => entry.args[0] !== undefined && entry.args[0].endsWith("WebKitWebProcess"));
            assert.ok(webProcesses.length >= 1, "no WebKitWebProcess in the application process tree");
            const bubblewrap = tree.filter(
                (entry) => entry.executable === "bwrap" || entry.args.some((arg) => arg.endsWith("/bwrap")),
            );
            assert.ok(bubblewrap.length >= 1, "sandbox bubblewrap processes were not found");
            const checked = [];
            for (const webProcess of webProcesses) {
                const status = processStatus(webProcess.pid);
                assert.equal(status.fields.NoNewPrivs, "1");
                assert.equal(status.fields.Seccomp, "2");
                assert.equal(status.fields.CapEff, "0000000000000000");
                const nested = (status.fields.NSpid ?? "").split(/\s+/).filter((part) => part.length > 0);
                assert.ok(nested.length >= 2, "web process is not in a nested pid namespace");
                checked.push({
                    pid: webProcess.pid,
                    noNewPrivs: status.fields.NoNewPrivs,
                    seccomp: status.fields.Seccomp,
                    capabilities: status.fields.CapEff,
                    nestedPid: nested.length,
                });
            }
            ctx.current.details = { userAgent, notifications, localClipboardWrite, clipboardWrite, clipboardRead, geolocation, media, sandbox: checked };
            assert.match(geolocation, /^denied:/, `geolocation=${geolocation}`);
            assert.match(localClipboardWrite, /^denied:/, `localClipboardWrite=${localClipboardWrite}`);
            assert.equal(clipboardWrite, "ok");
            assert.equal(typeof notifications, "string");
            await quitSession(entry);
        } finally {
            await entry.session.close();
        }
    },
};
