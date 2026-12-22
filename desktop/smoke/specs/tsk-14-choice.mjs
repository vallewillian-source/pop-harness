import assert from "node:assert/strict";
import { captureLocal, isConnectUrl, waitForSetupPage } from "../lib/flow.mjs";
import { role } from "../lib/page.mjs";

export default {
    id: "TSK-14",
    title: "TSK-14 clean profile shows the choice page",
    serverProfile: "local",
    async run(ctx) {
        await ctx.withApp("local", { scenario: "tsk-14", serverDataName: "tsk-14" }, async ({ page }) => {
            const setup = await waitForSetupPage(page);
            await setup.waitRole("heading", "Welcome to POP Harness (Tauri)", { exact: true });
            await setup.waitVisible(role("radio", { regex: "Use this computer as the server" }));
            await setup.waitVisible(role("radio", { regex: "Connect to an existing server" }));
            await setup.waitVisible({ text: "Recommended", exact: true });
            await setup.waitVisible(role("button", "Continue", { exact: true }));
            assert.equal(isConnectUrl(await setup.url()), false);
            assert.match(await setup.url(), /^tauri:\/\/localhost\/setup\.html/);
            await captureLocal(setup, ctx, "tsk-14-choice", "dark");
            await captureLocal(setup, ctx, "tsk-14-choice", "light");
        });
    },
};
