import assert from "node:assert/strict";
import {
    connectToServer,
    expectConsoleLogin,
    menuEvent,
    menuState,
    quitSession,
    waitForConnectPage,
    windowState,
} from "../lib/flow.mjs";
import { label, role } from "../lib/page.mjs";

export default {
    id: "TSK-05",
    title: "TSK-05 Change server opens the prefilled connect page and Cancel returns to the Console",
    serverProfile: "prompt",
    async run(ctx) {
        const entry = await ctx.open("prompt", { scenario: "tsk-05" });
        try {
            const { page } = entry;
            await connectToServer(page, ctx.serverOrigin, ctx.serverHost);
            await expectConsoleLogin(page);
            const state = await menuState(page);
            assert.ok(state.ids.includes("change-server"));
            assert.ok(state.topLevel.includes("Server"));
            assert.equal((await windowState(page)).windows, 1);
            assert.equal(await menuEvent(page, "change-server"), true);
            await waitForConnectPage(page, { timeout: 20000 });
            const input = label("Server address");
            await page.waitFor(
                "var el = __resolve(__args[0]); return Boolean(el && el.value === __args[1]);",
                [input, ctx.serverOrigin],
                { timeout: 15000, label: "prefilled server address" },
            );
            await page.waitVisible(role("button", "Cancel", { exact: true }));
            assert.match(await page.url(), /^tauri:\/\/localhost\/connect\.html/);
            await page.clickRole("button", "Cancel", { exact: true });
            await page.waitForUrl((url) => url === ctx.serverOrigin || url.startsWith(`${ctx.serverOrigin}/`), {
                timeout: 20000,
                label: "Console after Cancel",
            });
            await expectConsoleLogin(page);
            assert.equal((await windowState(page)).windows, 1);
            await quitSession(entry);
        } finally {
            await entry.session.close();
        }
    },
};
