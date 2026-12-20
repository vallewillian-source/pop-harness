import { readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { test, expect, closeTrackedApp } from "../harness/test";
import {
    connectToServer,
    expectConsoleLogin,
    findPage,
    isConnectPage,
    isRemoteUrl,
    launchDesktopApp,
    recordProfile,
    serverOrigin,
    userDataDir,
    waitForPage,
    webContentsUrls,
    windowUrls,
} from "../harness/desktop";

test("DSK-04 relaunch with the same user data opens the Console directly", async ({}, testInfo) => {
    await recordProfile(testInfo, "prompt");
    const userData = userDataDir("dsk-04");
    const first = await launchDesktopApp("prompt", userData);
    const initial = await connectToServer(first);
    await expectConsoleLogin(initial.remote);
    await closeTrackedApp(first);
    const settingsPath = join(userData, "settings.json");
    const settings = JSON.parse(readFileSync(settingsPath, "utf8")) as {
        schema?: unknown;
        server?: unknown;
        serverKind?: unknown;
    };
    expect(settings.schema).toBe(2);
    expect(settings.server).toBe(serverOrigin());
    expect(settings.serverKind).toBe("remote");
    if (process.platform !== "win32") {
        expect(statSync(settingsPath).mode & 0o777).toBe(0o600);
    }
    const second = await launchDesktopApp("prompt", userData);
    const remote = await waitForPage(second, (url) => isRemoteUrl(url), "remote Console after relaunch");
    await expectConsoleLogin(remote);
    await expect.poll(() => new URL(remote.url()).pathname).toBe("/login");
    expect(findPage(second, isConnectPage)).toBeUndefined();
    expect(windowUrls(second).some(isConnectPage)).toBe(false);
    const contents = await webContentsUrls(second);
    expect(contents.some(isConnectPage)).toBe(false);
    expect(contents.every((url) => url === "" || url === "about:blank" || isRemoteUrl(url))).toBe(true);
});
