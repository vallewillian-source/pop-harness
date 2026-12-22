import assert from "node:assert/strict";
import { chmodSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import {
    captureConsole,
    expectConsoleLogin,
    isSetupUrl,
    quitSession,
} from "../lib/flow.mjs";
import { ensureDir } from "../lib/harness.mjs";
import { role } from "../lib/page.mjs";

export default {
    id: "TSK-19",
    title: "TSK-19 schema-1 settings with a remote server open that server with no setup page",
    serverProfile: "local",
    async run(ctx) {
        const userData = join(ctx.root, "userdata", "tsk-19");
        ensureDir(userData, 0o700);
        const settingsFile = join(userData, "settings.json");
        const legacy = {
            schema: 1,
            server: ctx.serverOrigin,
            window: { bounds: null, maximized: false },
        };
        writeFileSync(settingsFile, `${JSON.stringify(legacy, null, 2)}\n`, { mode: 0o600 });
        chmodSync(settingsFile, 0o600);
        const entry = await ctx.open("local", {
            scenario: "tsk-19",
            userDataName: "tsk-19",
            serverDataName: "tsk-19",
        });
        try {
            const { page } = entry;
            await page.waitForUrl((url) => url === ctx.serverOrigin || url.startsWith(`${ctx.serverOrigin}/`), {
                timeout: 60000,
                label: "remote Console",
            });
            await expectConsoleLogin(page);
            assert.equal(isSetupUrl(await page.url()), false);
            assert.equal(await page.count(role("heading", "Welcome to POP Harness (Tauri)", { exact: true })), 0);
            const deadline = Date.now() + 20000;
            let parsed = null;
            while (Date.now() < deadline) {
                parsed = JSON.parse(readFileSync(settingsFile, "utf8"));
                if (parsed.schema === 2 && parsed.serverKind === "remote" && parsed.server === ctx.serverOrigin) {
                    break;
                }
                await delay(150);
            }
            assert.equal(parsed.schema, 2);
            assert.equal(parsed.serverKind, "remote");
            assert.equal(parsed.server, ctx.serverOrigin);
            await captureConsole(page, ctx, "tsk-19-remote-login", "dark");
            await captureConsole(page, ctx, "tsk-19-remote-login", "light");
            await quitSession(entry);
        } finally {
            await entry.session.close();
        }
    },
};
