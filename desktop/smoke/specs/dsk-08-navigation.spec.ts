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
    serverOrigin,
    userDataDir,
    waitForOpenedUrl,
    windowUrls,
} from "../harness/desktop";

test("DSK-08 navigation to a foreign origin is blocked and routed to the OS opener", async ({}, testInfo) => {
    await recordProfile(testInfo, "prompt");
    const app = await launchDesktopApp("prompt", userDataDir("dsk-08"));
    const { remote } = await connectToServer(app);
    await expectConsoleLogin(remote);
    const windowsBefore = await browserWindowCount(app);
    const pagesBefore = windowUrls(app).sort();
    const origin = serverOrigin();
    const locationUrl = "https://example.invalid/dsk-08/location-href";
    const anchorUrl = "https://example.invalid/dsk-08/link-navigation";
    const readLocation = async (): Promise<{ href: string; pathname: string; heading: string | null }> =>
        remote.evaluate(() => ({
            href: window.location.href,
            pathname: window.location.pathname,
            heading: document.querySelector("h1")?.textContent ?? null,
        }));
    await remote.evaluate((url) => {
        window.location.href = url;
    }, locationUrl);
    await waitForOpenedUrl(locationUrl);
    const afterLocation = await readLocation();
    expect(afterLocation.href).toBe(`${origin}/login`);
    expect(afterLocation.pathname).toBe("/login");
    expect(afterLocation.heading).toBe("Sign in to the Console");
    await remote.evaluate((url) => {
        const anchor = document.createElement("a");
        anchor.href = url;
        anchor.textContent = "external same tab";
        document.body.appendChild(anchor);
        anchor.click();
        anchor.remove();
    }, anchorUrl);
    await waitForOpenedUrl(anchorUrl);
    const afterAnchor = await readLocation();
    expect(afterAnchor.href).toBe(`${origin}/login`);
    expect(afterAnchor.pathname).toBe("/login");
    await remote.evaluate(() => {
        window.location.href = "file:///etc/hostname";
    }).catch(() => undefined);
    await delay(600);
    const afterFile = await readLocation();
    expect(afterFile.href).not.toContain("file://");
    expect(afterFile.href.startsWith(origin)).toBe(true);
    expect(afterFile.heading).toBe("Sign in to the Console");
    expect(readOpenLog()).toEqual(expect.arrayContaining([locationUrl, anchorUrl]));
    expect(readOpenLog().some((line) => line.startsWith("file:"))).toBe(false);
    expect(await browserWindowCount(app)).toBe(windowsBefore);
    expect(windowUrls(app).sort()).toEqual(pagesBefore);
    expect(isRemoteUrl(remote.url())).toBe(true);
});
