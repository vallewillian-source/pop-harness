import assert from "node:assert/strict";
import {
    connectToServer,
    expectConsoleLogin,
    isConnectUrl,
    quitSession,
} from "../lib/flow.mjs";
import { readPophState } from "../lib/harness.mjs";

export default {
    id: "TSK-12",
    title: "TSK-12 token login works and the session is gone after relaunch",
    serverProfile: "prompt",
    async run(ctx) {
        const first = await ctx.open("prompt", { scenario: "tsk-12", userDataName: "tsk-12" });
        try {
            const { page } = first;
            await connectToServer(page, ctx.serverOrigin, ctx.serverHost);
            await expectConsoleLogin(page);
            const state = readPophState(ctx);
            const token = state.token;
            assert.equal(typeof token, "string");
            assert.ok(token.length > 0);
            await page.fillLabel("Installation token", token);
            await page.clickRole("button", "Sign in", { exact: true });
            await page.waitRole("heading", "Companies", { timeout: 20000 });
            await page.waitForUrl((url) => new URL(url).pathname === "/orgs", {
                timeout: 20000,
                label: "organizations route",
            });
            const stored = await page.evalPlain("return window.sessionStorage.getItem('poph-console.sessao');");
            assert.notEqual(stored, null);
            await quitSession(first);
        } finally {
            await first.session.close();
        }

        const second = await ctx.open("prompt", { scenario: "tsk-12", userDataName: "tsk-12" });
        try {
            const { page } = second;
            await page.waitForUrl((url) => url === ctx.serverOrigin || url.startsWith(`${ctx.serverOrigin}/`), {
                timeout: 30000,
                label: "Console after relaunch",
            });
            await expectConsoleLogin(page);
            await page.waitForUrl((url) => new URL(url).pathname === "/login", { label: "login path after relaunch" });
            assert.equal(isConnectUrl(await page.url()), false);
            assert.ok((await page.url()).startsWith(ctx.serverOrigin));
            const sessionLength = await page.evalPlain("return window.sessionStorage.length;");
            assert.equal(sessionLength, 0);
            await quitSession(second);
        } finally {
            await second.session.close();
        }
    },
};
