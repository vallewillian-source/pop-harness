import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { IPC_CHANNELS } from "../shared/bridge.js";

const source = readFileSync(new URL("./connect.ts", import.meta.url), "utf8");

describe("sandboxed preload source", () => {
    it("is a self-contained CommonJS script without imports or exports", () => {
        expect(source).not.toMatch(/^\s*import\s/m);
        expect(source).not.toMatch(/^\s*export\s/m);
        expect(source).toContain('require("electron")');
        expect(source).not.toContain("../shared/");
        expect(source).not.toContain("./bridge");
    });

    it("exposes the desktop bridge on window", () => {
        expect(source).toContain('exposeInMainWorld("desktop"');
    });

    it("uses every bridge IPC channel and exposes every bridge method", () => {
        for (const channel of Object.values(IPC_CHANNELS)) {
            expect(source).toContain(`"${channel}"`);
        }
        for (const method of [
            "getServer",
            "testServer",
            "saveServer",
            "cancel",
            "retry",
            "locale",
            "localState",
            "localCheck",
            "localRunStep",
            "localCancel",
            "localSettingsGet",
            "localSettingsSet",
            "localStart",
            "localStop",
            "localRestart",
            "localRevealToken",
            "localOpenFolder",
            "choose",
            "localTestLlm",
            "backToChoice",
        ]) {
            expect(source).toContain(`${method}:`);
        }
    });
});
