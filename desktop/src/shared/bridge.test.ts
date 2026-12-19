import { describe, expect, it } from "vitest";
import { IPC_CHANNELS, type DesktopBridge } from "./bridge";

describe("desktop bridge contract", () => {
    it("uses unique namespaced channels", () => {
        const names = Object.values(IPC_CHANNELS);
        expect(new Set(names).size).toBe(names.length);
        for (const name of names) {
            expect(name.startsWith("desktop:")).toBe(true);
        }
    });

    it("declares the six bridge operations", () => {
        expect(Object.keys(IPC_CHANNELS).sort()).toEqual([
            "cancel",
            "getServer",
            "locale",
            "retry",
            "saveServer",
            "testServer",
        ]);
    });

    it("types a full bridge implementation", async () => {
        const bridge: DesktopBridge = {
            getServer: () => Promise.reject(new Error("unused")),
            testServer: async () => ({ ok: false, code: "invalid_address" }),
            saveServer: async () => ({ ok: false, code: "write_failed" }),
            cancel: async () => undefined,
            retry: async () => ({ ok: false, code: "timeout" }),
            locale: async () => "en-US",
        };
        await expect(bridge.testServer("")).resolves.toEqual({ ok: false, code: "invalid_address" });
        await expect(bridge.saveServer("http://localhost")).resolves.toEqual({ ok: false, code: "write_failed" });
        await expect(bridge.retry()).resolves.toEqual({ ok: false, code: "timeout" });
        await expect(bridge.locale()).resolves.toBe("en-US");
        await expect(bridge.cancel()).resolves.toBeUndefined();
    });

    it("keeps probe results discriminated", () => {
        const success = { ok: true as const, productName: "POP Harness", loginUrl: "" };
        const failure = { ok: false as const, code: "not_harness" as const };
        expect(success.ok).toBe(true);
        expect(failure.ok).toBe(false);
    });
});
