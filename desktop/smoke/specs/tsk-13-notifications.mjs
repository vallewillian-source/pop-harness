import assert from "node:assert/strict";
import { copyFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import {
    connectToServer,
    expectConsoleLogin,
    quitSession,
} from "../lib/flow.mjs";
import {
    notifierLogPath,
    readNotifierRecords,
    waitForNotifierRecord,
} from "../lib/harness.mjs";

export default {
    id: "TSK-13",
    title: "TSK-13 consoleHost notify records a fake notification and click activates the path",
    serverProfile: "prompt",
    async run(ctx) {
        const entry = await ctx.open("prompt", { scenario: "tsk-13" });
        try {
            const { page } = entry;
            await connectToServer(page, ctx.serverOrigin, ctx.serverHost);
            await expectConsoleLogin(page);
            const logPath = notifierLogPath(ctx.root);
            const activation = await page.evalWith(
                "var host = window.consoleHost; if (!host) return { hook: false }; window.__smokeActivationPaths = []; window.__smokeUnlisten = host.onActivate(function(path) { window.__smokeActivationPaths.push(path); }); return { hook: true };",
            );
            assert.equal(activation.hook, true);
            await delay(300);
            assert.equal(await page.call("window.consoleHost.isSupported()"), true);
            const rejected = await page.call(
                "window.consoleHost.notify(__args[0])",
                [
                    {
                        title: "Untrusted path",
                        body: "Rejected payload",
                        tag: "conversation:rejected",
                        url: "https://evil.example/inbox",
                    },
                ],
            );
            assert.equal(rejected, false);
            const accepted = await page.call(
                "window.consoleHost.notify(__args[0])",
                [
                    {
                        title: "Smoke notification",
                        body: "New message in the Smoke queue",
                        tag: "conversation:smoke-13",
                        url: "/inbox/conversation/smoke-13",
                        silent: true,
                    },
                ],
            );
            assert.equal(accepted, true);
            const shown = await waitForNotifierRecord(
                logPath,
                (record) => record.type === "show" && record.tag === "conversation:smoke-13",
                15000,
            );
            assert.equal(shown.type, "show");
            assert.equal(shown.tag, "conversation:smoke-13");
            assert.equal(shown.title, "Smoke notification");
            assert.equal(shown.body, "New message in the Smoke queue");
            assert.equal(shown.url, "/inbox/conversation/smoke-13");
            assert.equal(shown.silent, true);
            assert.equal(typeof shown.icon, "string");
            assert.ok(shown.icon.endsWith("/icons/icon.png"));
            assert.equal(await page.invoke("smoke_notify_click", { tag: "conversation:smoke-13" }), true);
            await page.waitFor(
                "return Array.isArray(window.__smokeActivationPaths) && window.__smokeActivationPaths.length === 1 && window.__smokeActivationPaths[0] === __args[0];",
                ["/inbox/conversation/smoke-13"],
                { timeout: 15000, label: "activation path from notification click" },
            );
            const clicked = await waitForNotifierRecord(
                logPath,
                (record) => record.type === "click" && record.tag === "conversation:smoke-13",
                15000,
            );
            assert.equal(clicked.type, "click");
            assert.equal(clicked.tag, "conversation:smoke-13");
            const records = readNotifierRecords(logPath);
            assert.equal(records.filter((record) => record.type === "show").length, 1);
            mkdirSync(ctx.out, { recursive: true });
            copyFileSync(logPath, join(ctx.out, "notifier.log"));
            await quitSession(entry);
        } finally {
            await entry.session.close();
        }
    },
};
