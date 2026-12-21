import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test, expect } from "../harness/test";
import {
    captureConsoleSignedIn,
    captureLocal,
    fillExact,
    recordProfile,
    waitForPage,
} from "../harness/desktop";
import {
    chooseLocalAndCompleteSetup,
    expectConsoleSignedIn,
    expectHealthz,
    launchLocalApp,
    localOriginFor,
    startSmokeFakeLlm,
    waitForSetupPage,
} from "../harness/local";

test("DSK-15 local setup with the fake LLM ends signed in and the test chat returns the stub reply", async ({}, testInfo) => {
    await recordProfile(testInfo, "local");
    const stub = await startSmokeFakeLlm();
    try {
        const { app, serverData } = await launchLocalApp("dsk-1516");
        const setup = await waitForSetupPage(app);
        await chooseLocalAndCompleteSetup(setup, {
            organizationName: "Smoke Organization",
            fakeLlm: stub,
            captureStep: async (step, page) => {
                await captureLocal(page, testInfo, `dsk-15-${step}`, "dark");
                await captureLocal(page, testInfo, `dsk-15-${step}`, "light");
            },
        });
        const origin = localOriginFor(serverData);
        const consolePage = await waitForPage(app, (url) => url.startsWith(origin), "local Console", 60_000);
        await expectConsoleSignedIn(consolePage);
        await expectHealthz(origin);
        const toml = readFileSync(join(serverData, "poph.toml"), "utf8");
        expect(toml).toContain(`url_base = "${stub.url}"`);
        expect(toml).toContain(`key_env = "POPH_DESKTOP_LLM_KEY"`);
        expect(toml).not.toContain(stub.key);
        await captureConsoleSignedIn(consolePage, testInfo, "dsk-15-console", "dark");
        await captureConsoleSignedIn(consolePage, testInfo, "dsk-15-console", "light");

        await consolePage.getByRole("link", { name: "Assistants" }).click();
        await consolePage.getByRole("button", { name: "New assistant" }).click();
        await consolePage.getByRole("heading", { level: 1, name: "New assistant" }).waitFor({ timeout: 30_000 });
        await fillExact(consolePage.getByLabel("Assistant name"), "Smoke Assistant");
        await consolePage.getByLabel("Default department").selectOption({ label: "Support" });
        await consolePage.getByRole("button", { name: /Next: How it speaks/ }).click();
        await consolePage.getByRole("button", { name: /Next: What it knows/ }).click();
        await consolePage.getByRole("button", { name: /Next: Review and create/ }).click();
        await consolePage.getByRole("heading", { name: "Ready to create" }).waitFor({ timeout: 30_000 });
        await expect(consolePage.getByRole("button", { name: "Create and test" })).toBeVisible();
        await consolePage.getByRole("button", { name: "Create and test" }).click();
        await consolePage.getByRole("button", { name: "New conversation" }).first().waitFor({ timeout: 30_000 });
        await consolePage.getByRole("button", { name: "New conversation" }).first().click();
        const messageBox = consolePage.getByRole("textbox", { name: "Message to the assistant" });
        await expect(messageBox).toBeVisible({ timeout: 90_000 });
        await fillExact(messageBox, "Hello from the smoke test");
        await consolePage.getByRole("button", { name: "Send", exact: true }).click();
        await expect(consolePage.getByText(stub.reply)).toBeVisible({ timeout: 90_000 });
        const chatRequests = stub.requests().filter((record) => record.kind === "chat");
        expect(chatRequests.length).toBeGreaterThan(0);
        expect(chatRequests.every((record) => record.authorization)).toBe(true);
        expect(chatRequests.every((record) => record.model === stub.model)).toBe(true);
    } finally {
        await stub.stop();
    }
});
