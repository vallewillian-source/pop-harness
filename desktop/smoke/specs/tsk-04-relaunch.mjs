import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { readFileSync, statSync } from "node:fs";
import { setTimeout as delay } from "node:timers/promises";
import {
    connectToServer,
    expectConsoleLogin,
    quitSession,
    settingsPath,
    windowState,
} from "../lib/flow.mjs";
import { role } from "../lib/page.mjs";

export default {
    id: "TSK-04",
    title: "TSK-04 relaunch with the same user data opens the Console directly",
    serverProfile: "prompt",
    async run(ctx) {
        const first = await ctx.open("prompt", { scenario: "tsk-04", userDataName: "tsk-04" });
        try {
            await connectToServer(first.page, ctx.serverOrigin, ctx.serverHost);
            await expectConsoleLogin(first.page);
            await quitSession(first);
        } finally {
            await first.session.close();
        }
        const settingsFile = settingsPath(first.userData);
        const settings = JSON.parse(readFileSync(settingsFile, "utf8"));
        assert.equal(settings.schema, 2);
        assert.equal(settings.server, ctx.serverOrigin);
        assert.equal(settings.serverKind, "remote");
        assert.equal(statSync(settingsFile).mode & 0o777, 0o600);

        const second = await ctx.open("prompt", { scenario: "tsk-04", userDataName: "tsk-04" });
        try {
            const { page, session } = second;
            await page.waitForUrl((url) => url === ctx.serverOrigin || url.startsWith(`${ctx.serverOrigin}/`), {
                timeout: 30000,
                label: "remote Console after relaunch",
            });
            await expectConsoleLogin(page);
            await page.waitForUrl((url) => new URL(url).pathname === "/login", { label: "login path" });
            assert.equal(await page.count(role("textbox", "Server address")), 0);
            assert.equal(await page.count(role("heading", "Connect to POP Harness (Tauri)", { exact: true })), 0);
            assert.ok((await page.url()).startsWith(ctx.serverOrigin));

            const before = await windowState(page);
            assert.equal(before.windows, 1);
            const child = spawn(ctx.appBin, session.options.args, {
                env: session.options.env,
                stdio: "ignore",
            });
            const outcome = await new Promise((resolvePromise, rejectPromise) => {
                const timer = setTimeout(() => {
                    child.kill("SIGKILL");
                    rejectPromise(new Error("second instance did not exit"));
                }, 15000);
                child.once("exit", (code, signal) => {
                    clearTimeout(timer);
                    resolvePromise({ code, signal });
                });
                child.once("error", (error) => {
                    clearTimeout(timer);
                    rejectPromise(error);
                });
            });
            assert.equal(outcome.code, 0);
            await delay(300);
            const after = await windowState(page);
            assert.equal(after.windows, 1);
            await expectConsoleLogin(page);
            await quitSession(second);
        } finally {
            await second.session.close();
        }
    },
};
