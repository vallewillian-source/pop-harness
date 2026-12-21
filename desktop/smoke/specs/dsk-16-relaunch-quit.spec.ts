import { test, expect, closeTrackedApp } from "../harness/test";
import { findPage, isSetupPage, recordProfile, waitForPage, windowUrls } from "../harness/desktop";
import {
    chooseLocalAndCompleteSetup,
    expectConsoleSignedIn,
    expectHealthz,
    expectNoLocalPophProcess,
    expectPortClosed,
    launchLocalApp,
    localOriginFor,
    localSetupStateExists,
    quitDesktopApp,
    readLocalStateFile,
    waitForSetupPage,
} from "../harness/local";

test("DSK-16 relaunch opens the local Console signed in and quit leaves no poph process", async ({}, testInfo) => {
    await recordProfile(testInfo, "local");
    const first = await launchLocalApp("dsk-1516");
    let origin: string;
    if (localSetupStateExists(first.serverData)) {
        origin = localOriginFor(first.serverData);
        const consolePage = await waitForPage(first.app, (url) => url.startsWith(origin), "local Console", 60_000);
        await expectConsoleSignedIn(consolePage);
    } else {
        const setup = await waitForSetupPage(first.app);
        await chooseLocalAndCompleteSetup(setup, { organizationName: "Smoke Organization" });
        origin = localOriginFor(first.serverData);
        const consolePage = await waitForPage(first.app, (url) => url.startsWith(origin), "local Console", 60_000);
        await expectConsoleSignedIn(consolePage);
    }
    await expectHealthz(origin);
    expect(findPage(first.app, isSetupPage)).toBeUndefined();

    const port = readLocalStateFile(first.serverData).port;
    expect(port).not.toBeNull();
    await quitDesktopApp(first.app);
    await expectNoLocalPophProcess(first.serverData);
    await expectPortClosed(port as number);
    await closeTrackedApp(first.app);

    const second = await launchLocalApp("dsk-1516");
    const relaunched = await waitForPage(
        second.app,
        (url) => url.startsWith(origin),
        "local Console after relaunch",
        60_000,
    );
    await expectConsoleSignedIn(relaunched);
    await expectHealthz(origin);
    expect(findPage(second.app, isSetupPage)).toBeUndefined();
    expect(windowUrls(second.app).some(isSetupPage)).toBe(false);

    await quitDesktopApp(second.app);
    await expectNoLocalPophProcess(second.serverData);
    await expectPortClosed(port as number);
    await closeTrackedApp(second.app);
});
