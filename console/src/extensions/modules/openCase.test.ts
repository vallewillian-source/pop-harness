import { afterEach, describe, expect, it, vi } from "vitest";
import { setToken } from "../../api/client";
import { FakeServer, apiError } from "../../testing/server";
import { ModuleError } from "./contract";
import { caseConversationId, createOpenCase } from "./openCase";

const ORG = "org_1";

function json(body: unknown, status = 200): { status: number; body: unknown; headers: Record<string, string> } {
    return { status, body, headers: { "content-type": "application/json" } };
}

afterEach(() => {
    setToken(null);
    vi.unstubAllGlobals();
});

describe("caseConversationId", () => {
    it("reads the conversation id from the case detail body", () => {
        expect(caseConversationId({ id: "case_1", conversation_id: "conv_9" })).toBe("conv_9");
    });

    it("returns null when the conversation is missing or malformed", () => {
        expect(caseConversationId({ id: "case_1", conversation_id: null })).toBeNull();
        expect(caseConversationId({ id: "case_1" })).toBeNull();
        expect(caseConversationId({ id: "case_1", conversation_id: "" })).toBeNull();
        expect(caseConversationId({ id: "case_1", conversation_id: "   " })).toBeNull();
        expect(caseConversationId({ id: "case_1", conversation_id: 42 })).toBeNull();
        expect(caseConversationId(null)).toBeNull();
        expect(caseConversationId("conv_9")).toBeNull();
        expect(caseConversationId(["conv_9"])).toBeNull();
    });
});

describe("createOpenCase", () => {
    it("navigates to the case conversation on success", async () => {
        const navigate = vi.fn();
        const loadCase = vi.fn(async () => ({ id: "case_1", conversation_id: "conv_9" }));
        const openCase = createOpenCase(ORG, navigate, loadCase);

        await openCase("case_1");

        expect(loadCase).toHaveBeenCalledWith(ORG, "case_1");
        expect(navigate).toHaveBeenCalledTimes(1);
        expect(navigate).toHaveBeenCalledWith(`/orgs/${ORG}/inbox/conv_9`);
    });

    it("encodes the org and conversation in the navigation target", async () => {
        const navigate = vi.fn();
        const openCase = createOpenCase("org 1", navigate, async () => ({
            id: "case_1",
            conversation_id: "conv/9",
        }));

        await openCase("case_1");

        expect(navigate).toHaveBeenCalledWith("/orgs/org%201/inbox/conv%2F9");
    });

    it("rejects with a typed failure when the case has no conversation", async () => {
        const navigate = vi.fn();
        const openCase = createOpenCase(ORG, navigate, async () => ({
            id: "case_1",
            conversation_id: null,
        }));

        await expect(openCase("case_1")).rejects.toEqual(
            new ModuleError("case_without_conversation"),
        );
        expect(navigate).not.toHaveBeenCalled();
    });

    it("rejects with a typed failure for an empty case id without loading", async () => {
        const navigate = vi.fn();
        const loadCase = vi.fn(async () => ({ conversation_id: "conv_9" }));
        const openCase = createOpenCase(ORG, navigate, loadCase);

        await expect(openCase("")).rejects.toEqual(new ModuleError("invalid_case_id"));
        await expect(openCase("   ")).rejects.toEqual(new ModuleError("invalid_case_id"));
        expect(loadCase).not.toHaveBeenCalled();
        expect(navigate).not.toHaveBeenCalled();
    });

    it("maps a loader failure to the typed unavailable failure and never navigates", async () => {
        const navigate = vi.fn();
        const openCase = createOpenCase(ORG, navigate, async () => {
            throw new Error("boom");
        });

        await expect(openCase("case_1")).rejects.toEqual(new ModuleError("case_unavailable"));
        expect(navigate).not.toHaveBeenCalled();
    });

    it("loads the case through the admin API with the session bearer", async () => {
        setToken("session-token");
        const server = new FakeServer()
            .respond(
                "GET",
                `/admin/v1/orgs/${ORG}/cases/case_1`,
                json({ id: "case_1", conversation_id: "conv_9" }),
            )
            .install();
        const navigate = vi.fn();
        const openCase = createOpenCase(ORG, navigate);

        await openCase("case_1");

        expect(navigate).toHaveBeenCalledWith(`/orgs/${ORG}/inbox/conv_9`);
        const call = server.callsFor("GET", `/admin/v1/orgs/${ORG}/cases/case_1`)[0];
        expect(call?.headers["authorization"]).toBe("Bearer session-token");
    });

    it("surfaces a missing case as a typed not-found failure", async () => {
        setToken("session-token");
        new FakeServer()
            .respond(
                "GET",
                `/admin/v1/orgs/${ORG}/cases/case_404`,
                apiError(404, "not_found", "case not found", null),
            )
            .install();
        const navigate = vi.fn();
        const openCase = createOpenCase(ORG, navigate);

        await expect(openCase("case_404")).rejects.toEqual(
            new ModuleError("case_not_found", 404),
        );
        expect(navigate).not.toHaveBeenCalled();
    });

    it("surfaces an HTTP failure as a typed unavailable failure with the status", async () => {
        setToken("session-token");
        new FakeServer()
            .respond(
                "GET",
                `/admin/v1/orgs/${ORG}/cases/case_1`,
                apiError(503, "unavailable", "down", null),
            )
            .install();
        const navigate = vi.fn();
        const openCase = createOpenCase(ORG, navigate);

        await expect(openCase("case_1")).rejects.toEqual(
            new ModuleError("case_unavailable", 503),
        );
        expect(navigate).not.toHaveBeenCalled();
    });

    it("surfaces a network failure as a typed unavailable failure and never navigates", async () => {
        setToken("session-token");
        new FakeServer().install();
        const navigate = vi.fn();
        const openCase = createOpenCase(ORG, navigate);

        await expect(openCase("case_1")).rejects.toEqual(new ModuleError("case_unavailable"));
        expect(navigate).not.toHaveBeenCalled();
    });
});
