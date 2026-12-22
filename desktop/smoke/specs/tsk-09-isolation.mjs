import assert from "node:assert/strict";
import { connectToServer, expectConsoleLogin, quitSession, waitForConnectPage } from "../lib/flow.mjs";

export default {
    id: "TSK-09",
    title: "TSK-09 the remote Console has only the consoleHost bridge and no desktop, require or process",
    serverProfile: "prompt",
    async run(ctx) {
        const entry = await ctx.open("prompt", { scenario: "tsk-09" });
        try {
            const { page } = entry;
            await waitForConnectPage(page);
            const localProbe = await page.evalPlain(
                "return { desktop: typeof window.desktop, consoleHost: typeof window.consoleHost, desktopKeys: typeof window.desktop === 'object' && window.desktop !== null ? Object.keys(window.desktop).sort() : [] };",
            );
            assert.equal(localProbe.desktop, "object");
            assert.equal(localProbe.consoleHost, "undefined");
            assert.equal(localProbe.desktopKeys.length, 20);
            assert.ok(localProbe.desktopKeys.includes("getServer"));
            assert.ok(localProbe.desktopKeys.includes("backToChoice"));

            await connectToServer(page, ctx.serverOrigin, ctx.serverHost);
            await expectConsoleLogin(page);
            const remoteProbe = await page.evalPlain(
                "return (function() { var host = window.consoleHost; var keys = typeof host === 'object' && host !== null ? Object.keys(host).sort() : []; var members = typeof host === 'object' && host !== null ? Object.fromEntries(Object.entries(host).map(function(entry) { return [entry[0], typeof entry[1]]; })) : {}; return { desktop: typeof window.desktop, require: typeof window.require, process: typeof window.process, consoleHost: typeof host, hostKeys: keys, hostMembers: members, versionType: typeof host === 'object' && host !== null ? typeof host.version : null, version: typeof host === 'object' && host !== null ? host.version : null }; })();",
            );
            assert.equal(remoteProbe.desktop, "undefined");
            assert.equal(remoteProbe.require, "undefined");
            assert.equal(remoteProbe.process, "undefined");
            assert.equal(remoteProbe.consoleHost, "object");
            assert.deepEqual(remoteProbe.hostKeys, ["isSupported", "localSession", "notify", "onActivate", "version"]);
            assert.deepEqual(remoteProbe.hostMembers, {
                isSupported: "function",
                localSession: "function",
                notify: "function",
                onActivate: "function",
                version: "number",
            });
            assert.equal(remoteProbe.versionType, "number");
            assert.equal(remoteProbe.version, 2);
            await quitSession(entry);
        } finally {
            await entry.session.close();
        }
    },
};
