import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import {
    captureConsoleSignedIn,
    captureLocal,
    chooseLocalAndCompleteSetup,
    expectConsoleSignedIn,
    quitSession,
    waitForSetupPage,
} from "../lib/flow.mjs";
import {
    expectHealthz,
    localOriginFor,
    startSmokeFakeLlm,
} from "../lib/harness.mjs";
import { label, role } from "../lib/page.mjs";

export default {
    id: "TSK-15",
    title: "TSK-15 local setup with the fake LLM ends signed in and the test chat returns the stub reply",
    serverProfile: "local",
    async run(ctx) {
        const stub = await startSmokeFakeLlm();
        const entry = await ctx.open("local", {
            scenario: "tsk-15",
            userDataName: "tsk-1516",
            serverDataName: "tsk-1516",
        });
        try {
            const { page } = entry;
            await waitForSetupPage(page);
            await chooseLocalAndCompleteSetup(page, ctx, {
                organizationName: "Smoke Organization",
                fakeLlm: stub,
                captureStep: async (step, target) => {
                    await captureLocal(target, ctx, `tsk-15-${step}`, "dark");
                    await captureLocal(target, ctx, `tsk-15-${step}`, "light");
                },
            });
            const origin = localOriginFor(entry.serverData);
            await page.waitForUrl((url) => url.startsWith(origin), {
                timeout: 60000,
                label: "local Console",
            });
            await expectConsoleSignedIn(page);
            await expectHealthz(origin);
            const toml = readFileSync(join(entry.serverData, "poph.toml"), "utf8");
            assert.ok(toml.includes(`url_base = "${stub.url}"`));
            assert.ok(toml.includes('key_env = "POPH_DESKTOP_LLM_KEY"'));
            assert.equal(toml.includes(stub.key), false);
            await captureConsoleSignedIn(page, ctx, "tsk-15-console", "dark");
            await captureConsoleSignedIn(page, ctx, "tsk-15-console", "light");

            await page.clickRole("link", "Assistants");
            await page.clickRole("button", "New assistant");
            await page.waitRole("heading", "New assistant", { exact: true, timeout: 30000 });
            await page.fillLabel("Assistant name", "Smoke Assistant");
            await page.selectOption(label("Default department"), "Support");
            await page.clickRole("button", { regex: "Next: How it speaks" });
            await page.clickRole("button", { regex: "Next: What it knows" });
            await page.clickRole("button", { regex: "Next: Review and create" });
            await page.waitRole("heading", "Ready to create");
            await page.waitVisible(role("button", "Create and test", { exact: true }));
            await page.clickRole("button", "Create and test", { exact: true });
            await page.waitVisible(role("button", "New conversation", { index: 0 }), { timeout: 30000 });
            await page.click(role("button", "New conversation", { index: 0 }));
            const messageBox = role("textbox", "Message to the assistant");
            await page.waitVisible(messageBox, { timeout: 90000 });
            await page.fill(messageBox, "Hello from the smoke test");
            await page.clickRole("button", "Send", { exact: true });
            await page.waitText(stub.reply, { timeout: 90000 });
            const chatRequests = stub.requests().filter((record) => record.kind === "chat");
            assert.ok(chatRequests.length > 0);
            assert.equal(chatRequests.every((record) => record.authorization), true);
            assert.equal(chatRequests.every((record) => record.model === stub.model), true);
            await quitSession(entry);
        } finally {
            await entry.session.close();
            await stub.stop();
        }
    },
};
