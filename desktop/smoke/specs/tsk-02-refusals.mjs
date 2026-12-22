import assert from "node:assert/strict";
import { createServer } from "node:http";
import { setTimeout as delay } from "node:timers/promises";
import { waitForConnectPage } from "../lib/flow.mjs";
import { label, role } from "../lib/page.mjs";

export default {
    id: "TSK-02",
    title: "TSK-02 invalid input and a non-Harness server are refused",
    serverProfile: "prompt",
    async run(ctx) {
        await ctx.withApp("prompt", { scenario: "tsk-02" }, async ({ page }) => {
            const connect = await waitForConnectPage(page);
            const input = label("Server address");
            await connect.fill(input, "ftp://example.com");
            await connect.waitVisible({ text: "Only http and https addresses are supported." });
            const invalid = await connect.evalWith(
                "var el = __resolve(__args[0]); return el ? el.getAttribute('aria-invalid') : null;",
                [input],
            );
            assert.equal(invalid, "true");
            await connect.clickRole("button", "Connect", { exact: true });
            await connect.waitText("Only http and https addresses are supported.");
            assert.match(await connect.url(), /^tauri:\/\/localhost\/connect\.html/);
            await connect.fill(input, "http://example.com/path");
            await connect.waitText("Enter only the server address, without a path.");
            await connect.clickRole("button", "Connect", { exact: true });
            await connect.waitText("Enter only the server address, without a path.");
            await connect.waitEnabled(input);
            assert.match(await connect.url(), /^tauri:\/\/localhost\/connect\.html/);

            const notHarness = createServer((_request, response) => {
                response.statusCode = 200;
                response.setHeader("content-type", "text/plain");
                response.end("not a harness server");
            });
            await new Promise((resolvePromise) => {
                notHarness.listen(0, "127.0.0.1", resolvePromise);
            });
            try {
                const port = notHarness.address().port;
                const address = `127.0.0.1:${port}`;
                await connect.fill(input, address);
                await connect.waitVisible({ text: `http://${address}` });
                await connect.clickRole("button", "Connect", { exact: true });
                await connect.waitAlertContaining("This address is not a POP Harness (Tauri) server.", {
                    timeout: 15000,
                });
                await connect.waitEnabled(input, { timeout: 10000 });
                await connect.waitEnabled(role("button", "Connect", { exact: true }));
                await connect.waitVisible(role("button", "Connect", { exact: true }));
                assert.match(await connect.url(), /^tauri:\/\/localhost\/connect\.html/);
                assert.equal(await connect.count(role("heading", "Sign in to the Console", { exact: true })), 0);
            } finally {
                if (typeof notHarness.closeAllConnections === "function") {
                    notHarness.closeAllConnections();
                }
                await new Promise((resolvePromise) => {
                    notHarness.close(() => resolvePromise());
                });
                await delay(50);
            }
        });
    },
};
