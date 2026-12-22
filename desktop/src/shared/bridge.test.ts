import { describe, expect, it } from "vitest";
import type { DesktopBridge, LocalServerState, LocalStepOutcome } from "./bridge";

const emptyState: LocalServerState = {
    status: "stopped",
    port: null,
    version: null,
    lastError: null,
    updatedAt: null,
    completedSteps: [],
};

const failedStep: LocalStepOutcome = {
    step: "check",
    ok: false,
    skipped: false,
    cancelled: false,
    output: "",
    error: { code: "unavailable", message: "unavailable", step: "check" },
    state: emptyState,
};

describe("desktop bridge contract", () => {
    it("types a full bridge implementation", async () => {
        const bridge: DesktopBridge = {
            getServer: () => Promise.reject(new Error("unused")),
            testServer: async () => ({ ok: false, code: "invalid_address" }),
            saveServer: async () => ({ ok: false, code: "write_failed" }),
            cancel: async () => undefined,
            retry: async () => ({ ok: false, code: "timeout" }),
            locale: async () => "en-US",
            localState: async () => emptyState,
            localCheck: async () => failedStep,
            localRunStep: async () => failedStep,
            localCancel: async () => undefined,
            localSettingsGet: async () => ({
                startAtLogin: false,
                keepRunning: false,
                setup: {
                    organizationName: null,
                    departmentName: null,
                    defaultLocale: null,
                    llmUrlBase: null,
                    llmModel: null,
                    installModel: true,
                    hasLlmKey: false,
                },
            }),
            localSettingsSet: async () => ({ ok: false, code: "invalid_settings" }),
            localStart: async () => emptyState,
            localStop: async () => emptyState,
            localRestart: async () => emptyState,
            localRevealToken: async () => ({ ok: false, code: "token_unavailable" }),
            localOpenFolder: async () => ({ ok: false, code: "open_failed" }),
            choose: async () => undefined,
            localTestLlm: async () => ({ ok: false, code: "invalid_url" }),
            backToChoice: async () => undefined,
        };
        await expect(bridge.testServer("")).resolves.toEqual({ ok: false, code: "invalid_address" });
        await expect(bridge.saveServer("http://localhost")).resolves.toEqual({ ok: false, code: "write_failed" });
        await expect(bridge.retry()).resolves.toEqual({ ok: false, code: "timeout" });
        await expect(bridge.locale()).resolves.toBe("en-US");
        await expect(bridge.cancel()).resolves.toBeUndefined();
        await expect(bridge.localState()).resolves.toEqual(emptyState);
        await expect(bridge.localRevealToken()).resolves.toEqual({ ok: false, code: "token_unavailable" });
        await expect(bridge.localTestLlm({ urlBase: "https://llm.example/v1", model: "model-a" })).resolves.toEqual({
            ok: false,
            code: "invalid_url",
        });
        await expect(bridge.backToChoice()).resolves.toBeUndefined();
    });

    it("keeps probe results discriminated", () => {
        const success = { ok: true as const, productName: "POP Harness", loginUrl: "" };
        const failure = { ok: false as const, code: "not_harness" as const };
        expect(success.ok).toBe(true);
        expect(failure.ok).toBe(false);
    });
});
