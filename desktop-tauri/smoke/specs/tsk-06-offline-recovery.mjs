import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import {
    captureLocal,
    connectToServer,
    expectConsoleLogin,
    isOfflineUrl,
    isRemoteUrl,
    quitSession,
    waitForConnectPage,
} from "../lib/flow.mjs";
import { label, role } from "../lib/page.mjs";

export default {
    id: "TSK-06",
    title: "TSK-06 stopped server shows the offline page and auto-retry recovers",
    serverProfile: "prompt",
    async run(ctx) {
        const entry = await ctx.open("prompt", { scenario: "tsk-06" });
        try {
            const { page } = entry;
            await connectToServer(page, ctx.serverOrigin, ctx.serverHost);
            await expectConsoleLogin(page);
            ctx.popControl("stop");
            try {
                await page.reload();
            } catch {
                void 0;
            }
            await page.waitForUrl((url) => isOfflineUrl(url), { timeout: 20000, label: "offline page" });
            await page.waitRole("heading", "Server unavailable", { exact: true, timeout: 20000 });
            await page.waitText(ctx.serverOrigin, { exact: true });
            const retry = role("button", "Try again", { exact: true });
            await page.waitEnabled(retry);
            await page.waitVisible(role("button", "Change server", { exact: true }));
            await captureLocal(page, ctx, "tsk-06-offline", "dark");
            await captureLocal(page, ctx, "tsk-06-offline", "light");
            await page.clickRole("button", "Change server", { exact: true });
            await waitForConnectPage(page, { timeout: 20000 });
            const input = label("Server address");
            await page.waitFor(
                "var el = __resolve(__args[0]); return Boolean(el && el.value === __args[1]);",
                [input, ctx.serverOrigin],
                { timeout: 15000, label: "prefilled server address from offline" },
            );
            await page.waitVisible(role("button", "Cancel", { exact: true }));
            await page.clickRole("button", "Cancel", { exact: true });
            await page.waitForUrl((url) => isOfflineUrl(url), { timeout: 15000, label: "offline page after Cancel" });
            await page.waitRole("heading", "Server unavailable", { exact: true, timeout: 15000 });
            assert.equal(isRemoteUrl(await page.url(), ctx.serverOrigin), false);
            ctx.popControl("restart");
            await page.waitForUrl((url) => isRemoteUrl(url, ctx.serverOrigin), {
                timeout: 40000,
                label: "Console after auto-retry",
            });
            await expectConsoleLogin(page);
            await quitSession(entry);
        } finally {
            await entry.session.close();
        }
    },
};
