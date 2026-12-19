import { test, expect } from "../harness/test";
import {
    browserWindowCount,
    clickMenuItem,
    connectToServer,
    expectConsoleLogin,
    findPage,
    isConnectPage,
    isRemoteUrl,
    launchDesktopApp,
    menuHasItem,
    recordProfile,
    serverOrigin,
    userDataDir,
    waitForChildViews,
    waitForPage,
    windowUrls,
} from "../harness/desktop";

test("DSK-05 Change server opens the prefilled connect page and Cancel returns to the Console", async ({}, testInfo) => {
    await recordProfile(testInfo, "prompt");
    const app = await launchDesktopApp("prompt", userDataDir("dsk-05"));
    const { remote } = await connectToServer(app);
    await expectConsoleLogin(remote);
    expect(await menuHasItem(app, "change-server")).toBe(true);
    await clickMenuItem(app, "change-server");
    const connect = await waitForPage(app, isConnectPage, "connect page after Change server");
    await expect(connect.getByLabel("Server address")).toHaveValue(serverOrigin(), { timeout: 15_000 });
    await expect(connect.getByRole("button", { name: "Cancel" })).toBeVisible();
    await waitForChildViews(app, 0);
    await expect.poll(() => windowUrls(app).some((url) => isRemoteUrl(url))).toBe(false);
    await connect.getByRole("button", { name: "Cancel" }).click();
    const back = await waitForPage(app, (url) => isRemoteUrl(url), "Console after Cancel");
    await expectConsoleLogin(back);
    await waitForChildViews(app, 1);
    expect(findPage(app, isConnectPage)).toBeDefined();
    expect(await browserWindowCount(app)).toBe(1);
});
