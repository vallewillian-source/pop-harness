import { describe, expect, it } from "vitest";
import {
    DEFAULT_GLOBAL_TOKEN_LABEL,
    DEFAULT_LLM_KEY_ENV,
    PROVISION_STEP_IDS,
    emptyLocalServerState,
} from "./types.js";

describe("local server types", () => {
    it("starts stopped with no port, version or completed steps", () => {
        expect(emptyLocalServerState()).toEqual({
            status: "stopped",
            port: null,
            version: null,
            lastError: null,
            updatedAt: null,
            completedSteps: [],
        });
    });

    it("returns a fresh state object on each call", () => {
        const first = emptyLocalServerState();
        first.completedSteps.push("check");
        expect(emptyLocalServerState().completedSteps).toEqual([]);
    });

    it("lists the provisioning steps in order", () => {
        expect(PROVISION_STEP_IDS).toEqual(["check", "config", "migrate", "model", "token", "organization"]);
    });

    it("exposes the default env names", () => {
        expect(DEFAULT_LLM_KEY_ENV).toBe("POPH_DESKTOP_LLM_KEY");
        expect(DEFAULT_GLOBAL_TOKEN_LABEL).toBe("desktop");
    });
});
