import { test, expect } from "../harness/test";
import {
    captureLocal,
    connectToServer,
    expectConsoleLogin,
    isConnectPage,
    isOfflinePage,
    isRemoteUrl,
    launchDesktopApp,
    recordProfile,
    runPophControl,
    serverOrigin,
    userDataDir,
    waitForPage,
    windowUrls,
} from "../harness/desktop";

test("DSK-06 stopped server shows the offline page and auto-retry recovers", async ({}, testInfo) => {
    await recordProfile(testInfo, "prompt");
    const app = await launchDesktopApp("prompt", userDataDir("dsk-06"));
    const { remote } = await connectToServer(app);
    await expectConsoleLogin(remote);
    runPophControl("stop");
    await remote.evaluate(() => window.location.reload()).catch(() => undefined);
    const offline = await waitForPage(app, isOfflinePage, "offline page");
    await expect(offline.getByRole("heading", { level: 1, name: "Server unavailable" })).toBeVisible({
        timeout: 20_000,
    });
    await expect(offline.getByText(serverOrigin(), { exact: true })).toBeVisible();
    await expect(offline.getByRole("button", { name: "Try again" })).toBeEnabled();
    await expect(offline.getByRole("button", { name: "Change server" })).toBeVisible();
    await captureLocal(offline, testInfo, "dsk-06-offline", "dark");
    await captureLocal(offline, testInfo, "dsk-06-offline", "light");
    await offline.getByRole("button", { name: "Change server" }).click();
    const connect = await waitForPage(app, isConnectPage, "connect page from offline");
    await expect(connect.getByLabel("Server address")).toHaveValue(serverOrigin(), { timeout: 15_000 });
    await expect(connect.getByRole("button", { name: "Cancel" })).toBeVisible();
    await connect.getByRole("button", { name: "Cancel" }).click();
    const offlineAgain = await waitForPage(app, isOfflinePage, "offline page after Cancel");
    await expect(offlineAgain.getByRole("heading", { level: 1, name: "Server unavailable" })).toBeVisible({
        timeout: 15_000,
    });
    expect(windowUrls(app).some((url) => isRemoteUrl(url))).toBe(false);
    runPophControl("restart");
    const recovered = await waitForPage(app, (url) => isRemoteUrl(url), "Console after auto-retry", 40_000);
    await expectConsoleLogin(recovered);
});
