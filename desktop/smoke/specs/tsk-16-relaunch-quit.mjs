import assert from "node:assert/strict";
import {
    chooseLocalAndCompleteSetup,
    expectConsoleSignedIn,
    quitSession,
    waitForSetupPage,
} from "../lib/flow.mjs";
import {
    expectHealthz,
    expectNoLocalPophProcess,
    expectPortClosed,
    localOriginFor,
    localSetupStateExists,
    readLocalStateFile,
} from "../lib/harness.mjs";
import { role } from "../lib/page.mjs";

export default {
    id: "TSK-16",
    title: "TSK-16 relaunch opens the local Console signed in and quit leaves no poph process",
    serverProfile: "local",
    async run(ctx) {
        const first = await ctx.open("local", {
            scenario: "tsk-16",
            userDataName: "tsk-1516",
            serverDataName: "tsk-1516",
        });
        let origin;
        let port = null;
        try {
            if (localSetupStateExists(first.serverData)) {
                origin = localOriginFor(first.serverData);
                await first.page.waitForUrl((url) => url.startsWith(origin), {
                    timeout: 60000,
                    label: "local Console",
                });
                await expectConsoleSignedIn(first.page);
            } else {
                await waitForSetupPage(first.page, { timeout: 30000 }).catch(() => undefined);
                await chooseLocalAndCompleteSetup(first.page, ctx, { organizationName: "Smoke Organization" });
                origin = localOriginFor(first.serverData);
                await first.page.waitForUrl((url) => url.startsWith(origin), {
                    timeout: 60000,
                    label: "local Console",
                });
                await expectConsoleSignedIn(first.page);
            }
            await expectHealthz(origin);
            const state = readLocalStateFile(first.serverData);
            port = state.port;
            assert.notEqual(port, null);
            await quitSession(first);
            await expectNoLocalPophProcess(first.serverData);
            await expectPortClosed(port);
        } finally {
            await first.session.close();
        }

        const second = await ctx.open("local", {
            scenario: "tsk-16",
            userDataName: "tsk-1516",
            serverDataName: "tsk-1516",
        });
        try {
            await second.page.waitForUrl((url) => url.startsWith(origin), {
                timeout: 60000,
                label: "local Console after relaunch",
            });
            await expectConsoleSignedIn(second.page);
            assert.equal(
                await second.page.count(role("heading", "Welcome to POP Harness (Tauri)", { exact: true })),
                0,
            );
            await expectHealthz(origin);
            await quitSession(second);
            await expectNoLocalPophProcess(second.serverData);
            await expectPortClosed(port);
        } finally {
            await second.session.close();
        }
    },
};
