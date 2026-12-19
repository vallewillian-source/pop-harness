import { test, expect } from "../harness/test";
import {
    allMenuLabels,
    expectConsoleLogin,
    findPage,
    isConnectPage,
    isRemoteUrl,
    launchDesktopApp,
    menuHasItem,
    recordProfile,
    topLevelMenuLabels,
    userDataDir,
    waitForPage,
    webContentsUrls,
    windowUrls,
} from "../harness/desktop";

test("DSK-11 fixed-mode profile opens the Console without connect page or Change server menu", async ({}, testInfo) => {
    await recordProfile(testInfo, "fixed");
    const app = await launchDesktopApp("fixed", userDataDir("dsk-11"));
    const remote = await waitForPage(app, (url) => isRemoteUrl(url), "fixed-mode Console");
    await expectConsoleLogin(remote);
    expect(findPage(app, isConnectPage)).toBeUndefined();
    expect(windowUrls(app).some(isConnectPage)).toBe(false);
    const contents = await webContentsUrls(app);
    expect(contents.some(isConnectPage)).toBe(false);
    expect(contents.every((url) => url === "" || url === "about:blank" || isRemoteUrl(url))).toBe(true);
    expect(await menuHasItem(app, "change-server")).toBe(false);
    expect(await topLevelMenuLabels(app)).not.toContain("Server");
    const labels = await allMenuLabels(app);
    expect(labels.some((label) => /change server/i.test(label))).toBe(false);
    const userAgent = await remote.evaluate(() => navigator.userAgent);
    expect(userAgent).toMatch(/PopHarnessDesktop\/\S+ \(test-fixed\)$/);
});
