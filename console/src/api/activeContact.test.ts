import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "./client";
import {
    ACTIVE_CONTACT_ERROR_CODES,
    activeContactBase,
    activeContactErrorCode,
    activeContactTargetsPath,
    checkActiveContact,
    conversationChangedExisting,
    disconnectedIntegrationId,
    isActiveContactErrorCode,
    listActiveContactTargets,
    openActiveContact,
    parseActiveContactExisting,
} from "./activeContact";
import { FakeServer, apiError } from "../testing/server";

let server = new FakeServer();

afterEach(() => {
    vi.unstubAllGlobals();
    server = new FakeServer();
});

describe("active contact paths", () => {
    it("encodes the org id", () => {
        expect(activeContactBase("a/b")).toBe("/admin/v1/orgs/a%2Fb/active-contact");
    });

    it("builds targets paths with paging, source and search", () => {
        expect(activeContactTargetsPath("org_1")).toBe(
            "/admin/v1/orgs/org_1/active-contact/targets",
        );
        expect(
            activeContactTargetsPath("org_1", {
                q: "  Ana ",
                source: "org",
                cursor: "cursor_2",
                limit: 25,
            }),
        ).toBe(
            "/admin/v1/orgs/org_1/active-contact/targets?q=Ana&source=org&cursor=cursor_2&limit=25",
        );
    });

    it("drops blank search terms, blank cursors and non-positive limits", () => {
        expect(
            activeContactTargetsPath("org_1", {
                q: "   ",
                source: " ",
                cursor: "",
                limit: 0,
            }),
        ).toBe("/admin/v1/orgs/org_1/active-contact/targets");
    });
});

describe("active contact client", () => {
    it("lists target sections", async () => {
        server
            .respond("GET", "/admin/v1/orgs/org_1/active-contact/targets", {
                status: 200,
                body: {
                    sections: [
                        {
                            source: "org",
                            label: "Company contacts",
                            items: [
                                {
                                    target: { kind: "contact", id: "ct_1" },
                                    name: "Alice Novak",
                                    phone: "+5511900000000",
                                    avatar_url: null,
                                    origins: [{ kind: "whatsapp", label: "Store" }],
                                },
                            ],
                            next_cursor: "next",
                        },
                    ],
                },
            })
            .install();

        const result = await listActiveContactTargets("org_1", { q: "Alice" });

        expect(result.sections).toHaveLength(1);
        expect(result.sections[0]?.items[0]?.name).toBe("Alice Novak");
        expect(server.calls[0]?.url).toContain("/active-contact/targets?q=Alice");
    });

    it("checks a number without writing", async () => {
        server
            .respond("POST", "/admin/v1/orgs/org_1/active-contact/check", {
                status: 200,
                body: {
                    contact: { name: null, phone: "+5511900000000", avatar_url: null },
                    channels: [
                        {
                            integration_id: "int_1",
                            label: "Company line",
                            personal_line: false,
                            selected: true,
                        },
                    ],
                    existing: null,
                    assistant: null,
                    suggested: "create",
                },
            })
            .install();

        const result = await checkActiveContact("org_1", {
            target: { kind: "phone", phone: "+5511900000000" },
            integration_id: null,
            destination: { kind: "personal" },
        });

        expect(result.suggested).toBe("create");
        expect(server.calls[0]?.body).toEqual({
            target: { kind: "phone", phone: "+5511900000000" },
            integration_id: null,
            destination: { kind: "personal" },
        });
    });

    it("opens a conversation with the confirmation fields", async () => {
        server
            .respond("POST", "/admin/v1/orgs/org_1/active-contact", {
                status: 201,
                body: { conversation_id: "conv_1", outcome: "created", personal: true },
            })
            .install();

        const result = await openActiveContact("org_1", {
            target: { kind: "contact", id: "ct_1" },
            integration_id: "int_1",
            destination: { kind: "department", department_id: "dep_1" },
            existing: "reopen",
            expected_version: 7,
            with_assistant: true,
        });

        expect(result).toEqual({
            conversation_id: "conv_1",
            outcome: "created",
            personal: true,
        });
        expect(server.calls[0]?.body).toEqual({
            target: { kind: "contact", id: "ct_1" },
            integration_id: "int_1",
            destination: { kind: "department", department_id: "dep_1" },
            existing: "reopen",
            expected_version: 7,
            with_assistant: true,
        });
    });

    it("surfaces the API error code", async () => {
        server
            .respond("POST", "/admin/v1/orgs/org_1/active-contact/check", {
                status: 409,
                body: {
                    code: "not_on_channel",
                    message: "the number does not have WhatsApp",
                    details: null,
                },
            })
            .install();

        await expect(
            checkActiveContact("org_1", {
                target: { kind: "phone", phone: "+5511900000000" },
                destination: { kind: "personal" },
            }),
        ).rejects.toMatchObject({ status: 409, code: "not_on_channel" });
    });

    it("handles an empty targets payload", async () => {
        server
            .respond("GET", "/admin/v1/orgs/org_1/active-contact/targets", {
                status: 200,
                body: {},
            })
            .install();

        expect(await listActiveContactTargets("org_1")).toEqual({ sections: [] });
    });

    it("leaves a rejected error response as the transport error", async () => {
        server
            .respond("POST", "/admin/v1/orgs/org_1/active-contact", apiError(409, "conversation_changed", "changed", {
                existing: null,
            }))
            .install();

        await expect(
            openActiveContact("org_1", {
                target: { kind: "contact", id: "ct_1" },
                destination: { kind: "personal" },
            }),
        ).rejects.toMatchObject({ code: "conversation_changed" });
    });
});

describe("active contact error helpers", () => {
    it("lists every contract error code", () => {
        expect(ACTIVE_CONTACT_ERROR_CODES).toEqual([
            "invalid_phone",
            "not_on_channel",
            "channel_check_failed",
            "channel_disconnected",
            "not_compatible",
            "rate_limited",
            "conversation_changed",
            "actor_required",
            "assistant_unavailable",
        ]);
        for (const code of ACTIVE_CONTACT_ERROR_CODES) {
            expect(isActiveContactErrorCode(code)).toBe(true);
            expect(activeContactErrorCode(new ApiError(409, code, code))).toBe(code);
        }
        expect(isActiveContactErrorCode("other")).toBe(false);
        expect(activeContactErrorCode(new ApiError(500, "other", "other"))).toBeNull();
        expect(activeContactErrorCode(new Error("boom"))).toBeNull();
    });

    it("reads the disconnected integration id from the details", () => {
        const error = new ApiError(409, "channel_disconnected", "disconnected", {
            integration_id: "int_7",
        });
        expect(disconnectedIntegrationId(error)).toBe("int_7");
        expect(disconnectedIntegrationId({ details: { integration_id: " " } })).toBeNull();
        expect(disconnectedIntegrationId(new Error("boom"))).toBeNull();
    });

    it("parses the changed conversation details", () => {
        const existing = {
            conversation_id: "conv_1",
            scope: "company",
            version: 8,
            status: "transferred",
            department: { id: "dep_1", name: "Sales" },
            attended_by: { kind: "human", name: "Bruno" },
        };
        const error = new ApiError(409, "conversation_changed", "changed", { existing });

        expect(conversationChangedExisting(error)).toEqual(existing);
        expect(parseActiveContactExisting(existing)).toEqual(existing);
    });

    it("accepts an existing conversation without department or attendant", () => {
        expect(
            parseActiveContactExisting({
                conversation_id: "conv_1",
                scope: "personal",
                version: 2,
                status: "closed",
                department: null,
                attended_by: null,
            }),
        ).toEqual({
            conversation_id: "conv_1",
            scope: "personal",
            version: 2,
            status: "closed",
            department: null,
            attended_by: null,
        });
    });

    it("rejects malformed existing conversations", () => {
        expect(parseActiveContactExisting(null)).toBeNull();
        expect(parseActiveContactExisting({ conversation_id: "", scope: "company", version: 1, status: "open" })).toBeNull();
        expect(parseActiveContactExisting({ conversation_id: "conv_1", scope: "company", version: -1, status: "open" })).toBeNull();
        expect(parseActiveContactExisting({ conversation_id: "conv_1", scope: "company", version: "7", status: "open" })).toBeNull();
        expect(
            parseActiveContactExisting({
                conversation_id: "conv_1",
                scope: "company",
                version: 1,
                status: "open",
                department: { id: "", name: "Sales" },
            }),
        ).toBeNull();
        expect(
            parseActiveContactExisting({
                conversation_id: "conv_1",
                scope: "company",
                version: 1,
                status: "open",
                attended_by: { kind: "", name: "Bruno" },
            }),
        ).toBeNull();
        expect(conversationChangedExisting(new ApiError(409, "conversation_changed", "changed"))).toBeNull();
    });
});
