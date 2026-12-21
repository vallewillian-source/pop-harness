import assert from "node:assert/strict";
import { setTimeout as delay } from "node:timers/promises";
import {
    connectToServer,
    expectConsoleLogin,
    isRemoteUrl,
    quitSession,
    windowState,
} from "../lib/flow.mjs";
import { readOpenLog, waitForOpenedUrl } from "../lib/harness.mjs";

export default {
    id: "TSK-07",
    title: "TSK-07 window.open and target blank foreign links open through the OS opener",
    serverProfile: "prompt",
    async run(ctx) {
        const entry = await ctx.open("prompt", { scenario: "tsk-07" });
        try {
            const { page } = entry;
            await connectToServer(page, ctx.serverOrigin, ctx.serverHost);
            await expectConsoleLogin(page);
            const before = await windowState(page);
            assert.equal(before.windows, 1);
            const pagesBefore = await page.url();
            const popupUrl = "https://example.invalid/tsk-07/window-open";
            const anchorUrl = "https://example.invalid/tsk-07/target-blank";
            await page.evalPlain(
                "var button = document.createElement('button'); button.id = 'smoke-open'; button.textContent = 'open'; button.addEventListener('click', function() { window.open(arguments[0], '_blank'); }.bind(null, arguments[0])); document.body.appendChild(button); return true;",
                [popupUrl],
            );
            await page.clickNativeCss("#smoke-open");
            await page.evalPlain("var button = document.getElementById('smoke-open'); if (button) button.remove(); return true;");
            await page.evalPlain(
                "var anchor = document.createElement('a'); anchor.id = 'smoke-anchor'; anchor.href = arguments[0]; anchor.target = '_blank'; anchor.textContent = 'external'; document.body.appendChild(anchor); return true;",
                [anchorUrl],
            );
            await page.clickNativeCss("#smoke-anchor");
            await page.evalPlain("var anchor = document.getElementById('smoke-anchor'); if (anchor) anchor.remove(); return true;");
            await waitForOpenedUrl(ctx.root, popupUrl);
            await waitForOpenedUrl(ctx.root, anchorUrl);
            await delay(500);
            const after = await windowState(page);
            assert.equal(after.windows, 1);
            assert.equal(await page.url(), pagesBefore);
            assert.equal(isRemoteUrl(await page.url(), ctx.serverOrigin), true);
            const log = readOpenLog(ctx.root);
            assert.ok(log.includes(popupUrl));
            assert.ok(log.includes(anchorUrl));
            await quitSession(entry);
        } finally {
            await entry.session.close();
        }
    },
};
