import { describe, expect, it } from "vitest";
import { renderHook, waitFor } from "@testing-library/react";
import { FakeServer } from "../testing/server";
import { getCapabilities, useCapabilities } from "./capabilities";

const ORG = "org_1";
const BODY = {
    llm: { configured: true, default_model: "gemini-3.8-flash-tiered" },
    search: { ready: false },
    handoff: { native_tool: true },
    contacts: { available: true },
};

describe("capabilities", () => {
    it("reads the instance capabilities of the org", async () => {
        const fake = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/capabilities`, {
                status: 200,
                body: BODY,
            })
            .install();

        const data = await getCapabilities(ORG);

        expect(data.llm).toEqual(BODY.llm);
        expect(data.search.ready).toBe(false);
        expect(fake.calls).toHaveLength(1);
        expect(fake.calls[0]?.url).toContain(`/admin/v1/orgs/${ORG}/capabilities`);
    });

    it("exposes configured and the default model through the hook", async () => {
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/capabilities`, {
                status: 200,
                body: BODY,
            })
            .install();

        const { result } = renderHook(() => useCapabilities(ORG));

        await waitFor(() => expect(result.current.loading).toBe(false));
        expect(result.current.capabilities?.llm.configured).toBe(true);
        expect(result.current.capabilities?.llm.default_model).toBe(
            "gemini-3.8-flash-tiered",
        );
    });

    it("stays empty without an org id", async () => {
        new FakeServer().install();

        const { result } = renderHook(() => useCapabilities(null));

        expect(result.current.capabilities).toBeNull();
        expect(result.current.loading).toBe(false);
    });
});
