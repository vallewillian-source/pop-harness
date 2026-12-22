import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import {
    connectToServer,
    expectConsoleLogin,
    isRemoteUrl,
    quitSession,
    waitWindowTitle,
    windowState,
} from "../lib/flow.mjs";
import { readOpenLog, waitForOpenedUrl } from "../lib/harness.mjs";

export default {
    id: "TSK-08",
    title: "TSK-08 navigation to a foreign origin is blocked and routed to the OS opener",
    serverProfile: "prompt",
    async run(ctx) {
        const entry = await ctx.open("prompt", { scenario: "tsk-08" });
        try {
            const { page } = entry;
            await connectToServer(page, ctx.serverOrigin, ctx.serverHost);
            await expectConsoleLogin(page);
            const before = await windowState(page);
            const pagesBefore = await page.url();
            const origin = ctx.serverOrigin;
            const locationUrl = "https://example.invalid/tsk-08/location-href";
            const anchorUrl = "https://example.invalid/tsk-08/link-navigation";
            const readLocation = "return { href: window.location.href, pathname: window.location.pathname, heading: document.querySelector('h1') ? document.querySelector('h1').textContent : null };";
            await page.evalPlain("window.location.href = arguments[0]; return true;", [locationUrl]).catch(() => undefined);
            await waitForOpenedUrl(ctx.root, locationUrl);
            await page.waitFor(
                "return location.href === __args[0] && document.querySelector('h1') && document.querySelector('h1').textContent === 'Sign in to the Console';",
                [`${origin}/login`],
                { timeout: 15000, label: "location unchanged after foreign navigation" },
            );
            const afterLocation = await page.evalPlain(readLocation);
            assert.equal(afterLocation.href, `${origin}/login`);
            assert.equal(afterLocation.pathname, "/login");
            assert.equal(afterLocation.heading, "Sign in to the Console");

            await page.evalPlain(
                "var anchor = document.createElement('a'); anchor.href = arguments[0]; anchor.textContent = 'external same tab'; document.body.appendChild(anchor); anchor.click(); anchor.remove(); return true;",
                [anchorUrl],
            );
            await waitForOpenedUrl(ctx.root, anchorUrl);
            const afterAnchor = await page.evalPlain(readLocation);
            assert.equal(afterAnchor.href, `${origin}/login`);
            assert.equal(afterAnchor.pathname, "/login");

            await page
                .evalPlain("window.location.href = 'file:///etc/hostname'; return true;")
                .catch(() => undefined);
            await delay(600);
            const afterFile = await page.evalPlain(readLocation);
            assert.equal(afterFile.href.includes("file://"), false);
            assert.equal(afterFile.href.startsWith(origin), true);
            assert.equal(afterFile.heading, "Sign in to the Console");
            const log = readOpenLog(ctx.root);
            assert.ok(log.includes(locationUrl));
            assert.ok(log.includes(anchorUrl));
            assert.equal(log.some((line) => line.startsWith("file:")), false);
            const after = await windowState(page);
            assert.equal(after.windows, before.windows);
            assert.equal(await page.url(), pagesBefore);
            assert.equal(isRemoteUrl(await page.url(), ctx.serverOrigin), true);

            await page.setDocumentTitle("Smoke Navigation Title 13");
            await waitWindowTitle(page, "Smoke Navigation Title 13");
            await expectConsoleLogin(page);
            await quitSession(entry);
        } finally {
            await entry.session.close();
        }
    },
};
