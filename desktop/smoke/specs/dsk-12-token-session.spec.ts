import { test, expect, closeTrackedApp } from "../harness/test";
import {
    connectToServer,
    fillSecretExact,
    expectConsoleLogin,
    findPage,
    isConnectPage,
    isRemoteUrl,
    launchDesktopApp,
    readPophState,
    recordProfile,
    userDataDir,
    waitForPage,
    windowUrls,
} from "../harness/desktop";

test("DSK-12 token login works and the session is gone after relaunch", async ({}, testInfo) => {
    await recordProfile(testInfo, "prompt");
    const userData = userDataDir("dsk-12");
    const first = await launchDesktopApp("prompt", userData);
    const { remote } = await connectToServer(first);
    await expectConsoleLogin(remote);
    const { token } = readPophState();
    expect(typeof token).toBe("string");
    expect(token.length).toBeGreaterThan(0);
    await fillSecretExact(remote.getByLabel("Installation token"), token);
    await remote.getByRole("button", { name: "Sign in" }).click();
    await expect(remote.getByRole("heading", { level: 1, name: "Companies" })).toBeVisible({ timeout: 20_000 });
    await expect.poll(() => new URL(remote.url()).pathname).toBe("/orgs");
    const stored = await remote.evaluate(() => window.sessionStorage.getItem("poph-console.sessao"));
    expect(stored).not.toBeNull();
    await closeTrackedApp(first);
    const second = await launchDesktopApp("prompt", userData);
    const loginAgain = await waitForPage(second, (url) => isRemoteUrl(url), "Console after relaunch");
    await expectConsoleLogin(loginAgain);
    await expect.poll(() => new URL(loginAgain.url()).pathname).toBe("/login");
    expect(findPage(second, isConnectPage)).toBeUndefined();
    expect(windowUrls(second).every((url) => isRemoteUrl(url))).toBe(true);
    const sessionLength = await loginAgain.evaluate(() => window.sessionStorage.length);
    expect(sessionLength).toBe(0);
});
