import { test, expect } from "../harness/test";
import {
    browserWindowCount,
    connectToServer,
    delay,
    expectConsoleLogin,
    isRemoteUrl,
    launchDesktopApp,
    readOpenLog,
    recordProfile,
    userDataDir,
    waitForOpenedUrl,
    windowUrls,
} from "../harness/desktop";

test("DSK-07 window.open and target blank foreign links open through the OS opener", async ({}, testInfo) => {
    await recordProfile(testInfo, "prompt");
    const app = await launchDesktopApp("prompt", userDataDir("dsk-07"));
    const { remote } = await connectToServer(app);
    await expectConsoleLogin(remote);
    const windowsBefore = await browserWindowCount(app);
    const pagesBefore = windowUrls(app).sort();
    const popupUrl = "https://example.invalid/dsk-07/window-open";
    const anchorUrl = "https://example.invalid/dsk-07/target-blank";
    await remote.evaluate((url) => {
        window.open(url, "_blank");
    }, popupUrl);
    await remote.evaluate((url) => {
        const anchor = document.createElement("a");
        anchor.href = url;
        anchor.target = "_blank";
        anchor.textContent = "external";
        document.body.appendChild(anchor);
        anchor.click();
        anchor.remove();
    }, anchorUrl);
    await waitForOpenedUrl(popupUrl);
    await waitForOpenedUrl(anchorUrl);
    await delay(500);
    expect(await browserWindowCount(app)).toBe(1);
    expect(windowsBefore).toBe(1);
    expect(windowUrls(app).sort()).toEqual(pagesBefore);
    expect(isRemoteUrl(remote.url())).toBe(true);
    expect(readOpenLog()).toEqual(expect.arrayContaining([popupUrl, anchorUrl]));
});
