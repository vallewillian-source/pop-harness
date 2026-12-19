import { copyFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { test, expect } from "../harness/test";
import {
    connectToServer,
    expectConsoleLogin,
    launchDesktopApp,
    outDir,
    recordProfile,
    smokeNotifierLogPath,
    userDataDir,
} from "../harness/desktop";
import { simulateNotifierClick } from "../harness/notifier";
import { readNotifierRecords, waitForNotifierRecord } from "../fake-notifier.mjs";

test("DSK-13 consoleHost notify records a fake notification and click activates the path", async ({}, testInfo) => {
    await recordProfile(testInfo, "prompt");
    const app = await launchDesktopApp("prompt", userDataDir("dsk-13"));
    const { remote } = await connectToServer(app);
    await expectConsoleLogin(remote);
    const logPath = smokeNotifierLogPath();
    const activation = await remote.evaluate(() => {
        const host = window.consoleHost;
        if (host === undefined) {
            return { hook: false };
        }
        const paths: string[] = [];
        (window as unknown as { __smokeActivationPaths?: string[] }).__smokeActivationPaths = paths;
        host.onActivate((path) => {
            paths.push(path);
        });
        return { hook: true };
    });
    expect(activation.hook).toBe(true);
    expect(await remote.evaluate(() => window.consoleHost?.isSupported())).toBe(true);
    expect(
        await remote.evaluate(() =>
            window.consoleHost?.notify({
                title: "Untrusted path",
                body: "Rejected payload",
                tag: "conversation:rejected",
                url: "https://evil.example/inbox",
            }),
        ),
    ).toBe(false);
    expect(
        await remote.evaluate(() =>
            window.consoleHost?.notify({
                title: "Smoke notification",
                body: "New message in the Smoke queue",
                tag: "conversation:smoke-13",
                url: "/inbox/conversation/smoke-13",
                silent: true,
            }),
        ),
    ).toBe(true);
    const shown = await waitForNotifierRecord(
        logPath,
        (record) => record.type === "show" && record.tag === "conversation:smoke-13",
    );
    expect(shown).toMatchObject({
        type: "show",
        tag: "conversation:smoke-13",
        title: "Smoke notification",
        body: "New message in the Smoke queue",
        url: "/inbox/conversation/smoke-13",
        silent: true,
    });
    expect(typeof shown.icon).toBe("string");
    expect(shown.icon.endsWith("/icons/icon.png")).toBe(true);
    expect(await simulateNotifierClick(app, "conversation:smoke-13")).toBe(true);
    await expect
        .poll(async () => remote.evaluate(() => (window as unknown as { __smokeActivationPaths?: string[] }).__smokeActivationPaths))
        .toEqual(["/inbox/conversation/smoke-13"]);
    const clicked = await waitForNotifierRecord(
        logPath,
        (record) => record.type === "click" && record.tag === "conversation:smoke-13",
    );
    expect(clicked).toMatchObject({ type: "click", tag: "conversation:smoke-13" });
    const records = readNotifierRecords(logPath);
    expect(records.filter((record) => record.type === "show")).toHaveLength(1);
    await testInfo.attach("fake-notifier-records.json", {
        body: Buffer.from(JSON.stringify(records, null, 2), "utf8"),
        contentType: "application/json",
    });
    mkdirSync(outDir(), { recursive: true });
    copyFileSync(logPath, join(outDir(), "notifier.log"));
});
