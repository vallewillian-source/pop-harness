import assert from "node:assert/strict";
import {
    captureConsole,
    connectToServer,
    expectConsoleLogin,
    quitSession,
} from "../lib/flow.mjs";

export default {
    id: "TSK-03",
    title: "TSK-03 a valid server opens the Console token login",
    serverProfile: "prompt",
    async run(ctx) {
        const entry = await ctx.open("prompt", { scenario: "tsk-03" });
        try {
            const { page } = entry;
            await connectToServer(page, ctx.serverOrigin, ctx.serverHost);
            await expectConsoleLogin(page);
            assert.equal(new URL(await page.url()).origin, ctx.serverOrigin);
            await page.waitForUrl((url) => new URL(url).pathname === "/login", { label: "login path" });
            await captureConsole(page, ctx, "tsk-03-login", "dark");
            await captureConsole(page, ctx, "tsk-03-login", "light");
            await expectConsoleLogin(page);
            await quitSession(entry);
        } finally {
            await entry.session.close();
        }
    },
};
