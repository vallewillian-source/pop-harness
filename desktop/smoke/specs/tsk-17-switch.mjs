import assert from "node:assert/strict";
import {
    captureLocal,
    chooseLocalAndCompleteSetup,
    expectConsoleLogin,
    expectConsoleSignedIn,
    isLocalServerUrl,
    isRemoteUrl,
    isSetupUrl,
    menuEvent,
    quitSession,
    waitForConnectPage,
    waitForSetupPage,
} from "../lib/flow.mjs";
import {
    expectPortClosed,
    localOriginFor,
    readLocalStateFile,
} from "../lib/harness.mjs";
import { label, role } from "../lib/page.mjs";

export default {
    id: "TSK-17",
    title: "TSK-17 switch local to remote stops the local server and back to local needs no reinstall",
    serverProfile: "local",
    async run(ctx) {
        const entry = await ctx.open("local", { scenario: "tsk-17", serverDataName: "tsk-17" });
        try {
            const { page, serverData } = entry;
            await waitForSetupPage(page);
            await chooseLocalAndCompleteSetup(page, ctx, { organizationName: "Smoke Organization" });
            const origin = localOriginFor(serverData);
            await page.waitForUrl((url) => url.startsWith(origin), { timeout: 60000, label: "local Console" });
            await expectConsoleSignedIn(page);
            const localPort = readLocalStateFile(serverData).port;
            assert.notEqual(localPort, null);

            assert.equal(await menuEvent(page, "local-server"), true);
            await page.waitForUrl((url) => isLocalServerUrl(url), { timeout: 30000, label: "local server page" });
            await page.waitRole("heading", "Local server", { exact: true });
            await page.waitText("Running", { exact: true });
            await page.waitVisible(role("button", "Use a remote server instead", { exact: true }));
            await captureLocal(page, ctx, "tsk-17-local-server", "dark");
            await captureLocal(page, ctx, "tsk-17-local-server", "light");

            await page.clickRole("button", "Use a remote server instead", { exact: true });
            const dialog = role("dialog");
            await page.waitVisible(dialog);
            await page.waitVisible(role("heading", "Stop the local server?", { exact: true, within: dialog }));
            await captureLocal(page, ctx, "tsk-17-stop-dialog", "dark");
            await captureLocal(page, ctx, "tsk-17-stop-dialog", "light");
            await page.click(role("button", "Stop", { exact: true, within: dialog }));

            await waitForConnectPage(page, { timeout: 30000 });
            await expectPortClosed(localPort);
            await page.fillLabel("Server address", ctx.serverHost);
            await page.clickRole("button", "Connect", { exact: true });
            await page.waitForUrl((url) => isRemoteUrl(url, ctx.serverOrigin), {
                timeout: 60000,
                label: "remote Console",
            });
            await expectConsoleLogin(page);
            assert.equal(isSetupUrl(await page.url()), false);

            assert.equal(await menuEvent(page, "change-server"), true);
            await waitForSetupPage(page, { timeout: 30000 });
            await page.waitRole("heading", "Welcome to POP Harness (Tauri)", { exact: true });
            await captureLocal(page, ctx, "tsk-17-choice", "dark");
            await captureLocal(page, ctx, "tsk-17-choice", "light");
            await page.clickRole("radio", { regex: "Use this computer as the server" });
            await page.clickRole("button", "Continue", { exact: true });
            await page.waitForUrl((url) => url.startsWith(origin), {
                timeout: 60000,
                label: "local Console after switching back",
            });
            await expectConsoleSignedIn(page);
            assert.equal(await page.count(role("heading", "Checking this computer", { exact: true })), 0);
            await quitSession(entry);
        } finally {
            await entry.session.close();
        }
    },
};
