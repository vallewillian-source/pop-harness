import { chmodSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test, expect } from "../harness/test";
import {
    captureConsole,
    expectConsoleLogin,
    findPage,
    isSetupPage,
    launchDesktopApp,
    recordProfile,
    serverOrigin,
    userDataDir,
    waitForPage,
    windowUrls,
} from "../harness/desktop";
import { serverDataDir } from "../harness/local";

test("DSK-19 schema-1 settings with a remote server open that server with no setup page", async ({}, testInfo) => {
    await recordProfile(testInfo, "local");
    const userData = userDataDir("dsk-19");
    const settingsPath = join(userData, "settings.json");
    const legacy = {
        schema: 1,
        server: serverOrigin(),
        window: { bounds: null, maximized: false },
    };
    writeFileSync(settingsPath, `${JSON.stringify(legacy, null, 2)}\n`, { mode: 0o600 });
    if (process.platform !== "win32") {
        chmodSync(settingsPath, 0o600);
    }
    const app = await launchDesktopApp("local", userData, { serverDataDir: serverDataDir("dsk-19") });
    const remote = await waitForPage(
        app,
        (url) => url === serverOrigin() || url.startsWith(`${serverOrigin()}/`),
        "remote Console",
        60_000,
    );
    await expectConsoleLogin(remote);
    expect(findPage(app, isSetupPage)).toBeUndefined();
    expect(windowUrls(app).some(isSetupPage)).toBe(false);
    await expect
        .poll(
            () => {
                const parsed = JSON.parse(readFileSync(settingsPath, "utf8")) as Record<string, unknown>;
                return { schema: parsed["schema"], serverKind: parsed["serverKind"], server: parsed["server"] };
            },
            { timeout: 20_000 },
        )
        .toEqual({ schema: 2, serverKind: "remote", server: serverOrigin() });
    await captureConsole(remote, testInfo, "dsk-19-remote-login", "dark");
    await captureConsole(remote, testInfo, "dsk-19-remote-login", "light");
});
