import { test, expect } from "../harness/test";
import {
    connectToServer,
    expectConsoleLogin,
    launchDesktopApp,
    recordProfile,
    userDataDir,
} from "../harness/desktop";

test("DSK-09 the remote Console has no desktop bridge and no require", async ({}, testInfo) => {
    await recordProfile(testInfo, "prompt");
    const app = await launchDesktopApp("prompt", userDataDir("dsk-09"));
    const { connect, remote } = await connectToServer(app);
    await expectConsoleLogin(remote);
    const remoteProbe = await remote.evaluate(() => ({
        desktop: typeof window.desktop,
        require: typeof require,
        process: typeof process,
    }));
    expect(remoteProbe.desktop).toBe("undefined");
    expect(remoteProbe.require).toBe("undefined");
    expect(remoteProbe.process).toBe("undefined");
    const localProbe = await connect.evaluate(() => ({ desktop: typeof window.desktop }));
    expect(localProbe.desktop).toBe("object");
});
