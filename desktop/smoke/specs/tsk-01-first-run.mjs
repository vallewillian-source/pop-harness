import assert from "node:assert/strict";
import { captureLocal, waitForConnectPage } from "../lib/flow.mjs";
import { role } from "../lib/page.mjs";

export default {
    id: "TSK-01",
    title: "TSK-01 first run shows the connect page",
    serverProfile: "prompt",
    async run(ctx) {
        await ctx.withApp("prompt", { scenario: "tsk-01" }, async ({ page }) => {
            const connect = await waitForConnectPage(page);
            const url = await connect.url();
            assert.equal(url, "tauri://localhost/connect.html");
            await connect.waitRole("heading", "Connect to POP Harness (Tauri)", { exact: true });
            const input = role("textbox", "Server address");
            await connect.waitVisible(input);
            assert.equal(await connect.inputValue(input), "");
            await connect.waitVisible(role("button", "Connect", { exact: true }));
            assert.equal(await connect.count(role("button", "Cancel", { exact: true })), 0);
            assert.equal(await connect.count(role("heading", "Sign in to the Console", { exact: true })), 0);
            await captureLocal(connect, ctx, "tsk-01-connect", "dark");
            await captureLocal(connect, ctx, "tsk-01-connect", "light");
        });
    },
};
