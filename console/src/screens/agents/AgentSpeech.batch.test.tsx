import { cleanup, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { ActionExecutor, AffordanceRegistry } from "../../assistant";
import { mountInstructions } from "../../testing/portraits";

afterEach(() => cleanup());

describe("instructions batch from the portrait", () => {
    it("fills the tone and the greeting and turns save into an R1 tray candidate", async () => {
        const registry = new AffordanceRegistry();
        mountInstructions(registry);
        await waitFor(() => {
            if (!registry.has("agents.save")) throw new Error("portrait not ready");
        });

        const executor = new ActionExecutor(registry, {
            screen: {
                route: "agents.instructions",
                level: "write",
                scope: "agent:agent_portrait",
            },
        });
        const result = await executor.run([
            { type: "select", id: "agents.tone", value: "casual" },
            {
                type: "fill",
                id: "agents.greeting",
                value: "Welcome customers and schedule visits.",
            },
            { type: "click", id: "agents.save" },
        ]);

        expect(result.outcome).toBe("ok");
        expect(result.trayCandidate?.affordanceId).toBe("agents.save");
        expect(result.trayCandidate?.risk).toBe("R1");
        expect(result.trayCandidate?.destructive).toBe(false);
        expect(result.trayCandidate?.diff).toContain("agents.tone");
        expect(result.trayCandidate?.diff).toContain("agents.greeting");
        expect(registry.get("agents.tone")?.value).toBe("casual");
    });
});
