import { test, expect } from "../harness/test";
import {
    connectToServer,
    expectConsoleLogin,
    launchDesktopApp,
    recordProfile,
    userDataDir,
} from "../harness/desktop";

test("DSK-09 the remote Console has only the consoleHost bridge and no desktop, require or process", async ({}, testInfo) => {
    await recordProfile(testInfo, "prompt");
    const app = await launchDesktopApp("prompt", userDataDir("dsk-09"));
    const { connect, remote } = await connectToServer(app);
    await expectConsoleLogin(remote);
    const remoteProbe = await remote.evaluate(() => {
        const host = window.consoleHost;
        const hostKeys = typeof host === "object" && host !== null ? Object.keys(host).sort() : [];
        const hostMembers =
            typeof host === "object" && host !== null
                ? Object.fromEntries(Object.entries(host).map(([key, value]) => [key, typeof value]))
                : {};
        return {
            desktop: typeof window.desktop,
            require: typeof require,
            process: typeof process,
            consoleHost: typeof host,
            hostKeys,
            hostMembers,
            version: typeof host === "object" && host !== null ? host.version : null,
        };
    });
    expect(remoteProbe.desktop).toBe("undefined");
    expect(remoteProbe.require).toBe("undefined");
    expect(remoteProbe.process).toBe("undefined");
    expect(remoteProbe.consoleHost).toBe("object");
    expect(remoteProbe.hostKeys).toEqual(["isSupported", "localSession", "notify", "onActivate", "version"]);
    expect(remoteProbe.hostMembers).toEqual({
        isSupported: "function",
        localSession: "function",
        notify: "function",
        onActivate: "function",
        version: "number",
    });
    expect(remoteProbe.version).toBe(2);
    const localProbe = await connect.evaluate(() => ({
        desktop: typeof window.desktop,
        consoleHost: typeof window.consoleHost,
    }));
    expect(localProbe.desktop).toBe("object");
    expect(localProbe.consoleHost).toBe("undefined");
});
