import { test, expect } from "../harness/test";
import {
    captureLocal,
    clickMenuItem,
    expectConsoleLogin,
    fillExact,
    findPage,
    isSetupPage,
    recordProfile,
    serverHost,
    serverOrigin,
    waitForConnectPage,
    waitForPage,
} from "../harness/desktop";
import {
    chooseLocalAndCompleteSetup,
    expectConsoleSignedIn,
    expectPortClosed,
    launchLocalApp,
    localOriginFor,
    readLocalStateFile,
    waitForLocalServerPage,
    waitForSetupPage,
} from "../harness/local";

test("DSK-17 switch local to remote stops the local server and back to local needs no reinstall", async ({}, testInfo) => {
    await recordProfile(testInfo, "local");
    const { app, serverData } = await launchLocalApp("dsk-17");
    const setup = await waitForSetupPage(app);
    await chooseLocalAndCompleteSetup(setup, { organizationName: "Smoke Organization" });
    const origin = localOriginFor(serverData);
    const localConsole = await waitForPage(app, (url) => url.startsWith(origin), "local Console", 60_000);
    await expectConsoleSignedIn(localConsole);

    await clickMenuItem(app, "local-server");
    const localPage = await waitForLocalServerPage(app);
    await expect(localPage.getByText("Running", { exact: true }).first()).toBeVisible();
    await captureLocal(localPage, testInfo, "dsk-17-local-server", "dark");
    await captureLocal(localPage, testInfo, "dsk-17-local-server", "light");

    await localPage.getByRole("button", { name: "Use a remote server instead" }).click();
    const dialog = localPage.getByRole("dialog");
    await expect(dialog.getByRole("heading", { name: "Stop the local server?" })).toBeVisible();
    await captureLocal(localPage, testInfo, "dsk-17-stop-dialog", "dark");
    await captureLocal(localPage, testInfo, "dsk-17-stop-dialog", "light");
    await dialog.getByRole("button", { name: "Stop", exact: true }).click();

    const connect = await waitForConnectPage(app);
    const port = readLocalStateFile(serverData).port;
    expect(port).not.toBeNull();
    await expectPortClosed(port as number);
    await fillExact(connect.getByLabel("Server address"), serverHost());
    await connect.getByRole("button", { name: "Connect" }).click();
    const remote = await waitForPage(app, (url) => url === serverOrigin() || url.startsWith(`${serverOrigin()}/`), "remote Console", 60_000);
    await expectConsoleLogin(remote);
    expect(findPage(app, isSetupPage)).toBeUndefined();

    await clickMenuItem(app, "change-server");
    const choice = await waitForSetupPage(app);
    await expect(choice.getByRole("heading", { level: 1, name: "Welcome to POP Harness" })).toBeVisible();
    await captureLocal(choice, testInfo, "dsk-17-choice", "dark");
    await captureLocal(choice, testInfo, "dsk-17-choice", "light");
    await choice.getByRole("button", { name: /Use this computer as the server/ }).click();
    await choice.getByRole("button", { name: "Continue", exact: true }).click();
    const backLocal = await waitForPage(app, (url) => url.startsWith(origin), "local Console after switching back", 60_000);
    await expectConsoleSignedIn(backLocal);
    await expect(backLocal.getByRole("heading", { level: 1, name: "Checking this computer" })).toHaveCount(0);
});
