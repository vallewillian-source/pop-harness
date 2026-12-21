import assert from "node:assert/strict";
import {
    expectConsoleLogin,
    isRemoteUrl,
    menuState,
    quitSession,
    windowState,
} from "../lib/flow.mjs";
import { role } from "../lib/page.mjs";

export default {
    id: "TSK-11",
    title: "TSK-11 fixed-mode profile opens the Console without connect page or Change server menu",
    serverProfile: "fixed",
    async run(ctx) {
        const entry = await ctx.open("fixed", { scenario: "tsk-11" });
        try {
            const { page } = entry;
            await page.waitForUrl((url) => isRemoteUrl(url, ctx.serverOrigin), {
                timeout: 30000,
                label: "fixed-mode Console",
            });
            await expectConsoleLogin(page);
            assert.equal(await page.count(role("textbox", "Server address")), 0);
            assert.equal(await page.count(role("heading", "Welcome to POP Harness (Tauri)", { exact: true })), 0);
            assert.match(await page.url(), new RegExp(`^${ctx.serverOrigin.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}/`));
            const state = await menuState(page);
            assert.equal(state.ids.includes("change-server"), false);
            assert.equal(state.ids.includes("local-server"), false);
            assert.equal(state.topLevel.includes("Server"), false);
            assert.equal(state.labels.some((item) => /change server/i.test(item)), false);
            const userAgent = await page.evalPlain("return navigator.userAgent;");
            assert.match(userAgent, /PopHarnessDesktop\/\S+ \(test-fixed\)$/);
            assert.equal((await windowState(page)).windows, 1);
            await quitSession(entry);
        } finally {
            await entry.session.close();
        }
    },
};
