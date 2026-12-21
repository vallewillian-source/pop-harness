import { test, expect } from "../harness/test";
import { captureLocal, recordProfile, waitForPage } from "../harness/desktop";
import {
    expectConsoleSignedIn,
    finishSetupFromOrgStep,
    launchLocalApp,
    localOriginFor,
    occupyDefaultLocalPorts,
    waitForSetupPage,
} from "../harness/local";

test("DSK-18 busy ports fail the check with Try again and setup recovers", async ({}, testInfo) => {
    await recordProfile(testInfo, "local");
    const release = await occupyDefaultLocalPorts();
    let recovered = false;
    try {
        const { app, serverData } = await launchLocalApp("dsk-18");
        const setup = await waitForSetupPage(app);
        await setup.getByRole("button", { name: /Use this computer as the server/ }).click();
        await setup.getByRole("button", { name: "Continue", exact: true }).click();
        await setup.getByRole("heading", { level: 1, name: "Checking this computer" }).waitFor({ timeout: 30_000 });
        await expect(setup.getByText("Already in use by another app. Close it and try again.")).toBeVisible({
            timeout: 60_000,
        });
        await expect(setup.getByRole("button", { name: /Try again/ })).toBeVisible();
        await captureLocal(setup, testInfo, "dsk-18-check-failure", "dark");
        await captureLocal(setup, testInfo, "dsk-18-check-failure", "light");
        await release();
        recovered = true;
        await setup.getByRole("button", { name: /Try again/ }).click();
        const continueCheck = setup.getByRole("button", { name: "Continue", exact: true });
        await expect(continueCheck).toBeEnabled({ timeout: 60_000 });
        await continueCheck.click();
        await finishSetupFromOrgStep(setup, { organizationName: "Smoke Organization" });
        const origin = localOriginFor(serverData);
        const consolePage = await waitForPage(app, (url) => url.startsWith(origin), "local Console", 60_000);
        await expectConsoleSignedIn(consolePage);
    } finally {
        if (!recovered) {
            await release();
        }
    }
});
