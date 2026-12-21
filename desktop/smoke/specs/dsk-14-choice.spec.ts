import { test, expect } from "../harness/test";
import {
    captureLocal,
    findPage,
    isConnectPage,
    isSetupPage,
    launchDesktopApp,
    recordProfile,
    userDataDir,
    windowUrls,
} from "../harness/desktop";
import { serverDataDir, waitForSetupPage } from "../harness/local";

test("DSK-14 clean profile shows the choice page", async ({}, testInfo) => {
    await recordProfile(testInfo, "local");
    const app = await launchDesktopApp("local", userDataDir("dsk-14"), {
        serverDataDir: serverDataDir("dsk-14"),
    });
    const setup = await waitForSetupPage(app);
    await expect(setup.getByRole("heading", { level: 1, name: "Welcome to POP Harness" })).toBeVisible();
    await expect(setup.getByRole("button", { name: /Use this computer as the server/ })).toBeVisible();
    await expect(setup.getByRole("button", { name: /Connect to an existing server/ })).toBeVisible();
    await expect(setup.getByText("Recommended")).toBeVisible();
    await expect(setup.getByRole("button", { name: "Continue", exact: true })).toBeVisible();
    expect(findPage(app, isConnectPage)).toBeUndefined();
    expect(windowUrls(app).every(isSetupPage)).toBe(true);
    await captureLocal(setup, testInfo, "dsk-14-choice", "dark");
    await captureLocal(setup, testInfo, "dsk-14-choice", "light");
});
