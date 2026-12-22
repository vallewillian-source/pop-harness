import assert from "node:assert/strict";
import {
    captureLocal,
    expectConsoleSignedIn,
    finishSetupFromOrgStep,
    quitSession,
    waitForSetupPage,
} from "../lib/flow.mjs";
import {
    localOriginFor,
    occupyDefaultLocalPorts,
} from "../lib/harness.mjs";
import { role } from "../lib/page.mjs";

export default {
    id: "TSK-18",
    title: "TSK-18 busy ports fail the check with Try again and setup recovers",
    serverProfile: "local",
    async run(ctx) {
        const release = await occupyDefaultLocalPorts();
        let recovered = false;
        const entry = await ctx.open("local", { scenario: "tsk-18", serverDataName: "tsk-18" });
        try {
            const { page, serverData } = entry;
            await waitForSetupPage(page);
            await page.clickRole("radio", { regex: "Use this computer as the server" });
            await page.clickRole("button", "Continue", { exact: true });
            await page.waitRole("heading", "Checking this computer", { exact: true, timeout: 30000 });
            await page.waitText("Already in use by another app. Close it and try again.", {
                timeout: 60000,
            });
            await page.waitVisible(role("button", { regex: "Try again" }));
            await captureLocal(page, ctx, "tsk-18-check-failure", "dark");
            await captureLocal(page, ctx, "tsk-18-check-failure", "light");
            await release();
            recovered = true;
            await page.clickRole("button", { regex: "Try again" });
            const continueButton = role("button", "Continue", { exact: true });
            await page.waitEnabled(continueButton, { timeout: 60000 });
            await page.click(continueButton, { exact: true });
            await finishSetupFromOrgStep(page, ctx, { organizationName: "Smoke Organization" });
            const origin = localOriginFor(serverData);
            await page.waitForUrl((url) => url.startsWith(origin), { timeout: 60000, label: "local Console" });
            await expectConsoleSignedIn(page);
            await quitSession(entry);
        } finally {
            if (!recovered) {
                await release();
            }
            await entry.session.close();
        }
    },
};
