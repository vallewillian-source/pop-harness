import { test, expect } from "../harness/test";
import {
    captureConsole,
    connectToServer,
    expectConsoleLogin,
    launchDesktopApp,
    recordProfile,
    serverOrigin,
    userDataDir,
} from "../harness/desktop";

test("DSK-03 a valid server opens the Console token login", async ({}, testInfo) => {
    await recordProfile(testInfo, "prompt");
    const app = await launchDesktopApp("prompt", userDataDir("dsk-03"));
    const { remote } = await connectToServer(app);
    await expectConsoleLogin(remote);
    expect(new URL(remote.url()).origin).toBe(serverOrigin());
    await expect.poll(() => new URL(remote.url()).pathname).toBe("/login");
    await captureConsole(remote, testInfo, "dsk-03-login", "dark");
    await captureConsole(remote, testInfo, "dsk-03-login", "light");
    await expectConsoleLogin(remote);
});
