import { test, expect } from "../harness/test";
import {
    captureLocal,
    findPage,
    isConnectPage,
    isRemoteUrl,
    launchDesktopApp,
    recordProfile,
    userDataDir,
    waitForConnectPage,
    windowUrls,
} from "../harness/desktop";

test("DSK-01 first run shows the connect page", async ({}, testInfo) => {
    await recordProfile(testInfo, "prompt");
    const app = await launchDesktopApp("prompt", userDataDir("dsk-01"));
    const connect = await waitForConnectPage(app);
    await expect(connect.getByRole("heading", { level: 1, name: "Connect to POP Harness" })).toBeVisible();
    const input = connect.getByLabel("Server address");
    await expect(input).toBeVisible();
    await expect(input).toHaveValue("");
    await expect(connect.getByRole("button", { name: "Connect" })).toBeVisible();
    await expect(connect.getByRole("button", { name: "Cancel" })).toHaveCount(0);
    expect(findPage(app, (url) => isRemoteUrl(url))).toBeUndefined();
    expect(windowUrls(app).every(isConnectPage)).toBe(true);
    await captureLocal(connect, testInfo, "dsk-01-connect", "dark");
    await captureLocal(connect, testInfo, "dsk-01-connect", "light");
});
