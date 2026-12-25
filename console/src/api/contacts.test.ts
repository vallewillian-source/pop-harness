import { afterEach, describe, expect, it, vi } from "vitest";
import {
    contactsChangedMatches,
    getContact,
    listContactChannels,
    listContacts,
    listContactsPath,
    listContactSources,
    parseContactsChanged,
    refreshContact,
    requestContactSync,
    startContactConversation,
} from "./contacts";
import { FakeServer } from "../testing/server";

let server = new FakeServer();

afterEach(() => {
    vi.unstubAllGlobals();
    server = new FakeServer();
});

describe("listContactsPath", () => {
    it("builds the org listing without query when no filter is set", () => {
        expect(listContactsPath("org_1")).toBe("/admin/v1/orgs/org_1/contacts");
    });

    it("carries integration, search term and paging", () => {
        expect(listContactsPath("org_1", { integrationId: "int_9", q: " Novak ", offset: 200, limit: 100 })).toBe(
            "/admin/v1/orgs/org_1/contacts?integration_id=int_9&q=Novak&offset=200&limit=100",
        );
    });

    it("drops a blank search term and a zero offset", () => {
        expect(listContactsPath("org_1", { q: "   ", offset: 0, limit: 50 })).toBe(
            "/admin/v1/orgs/org_1/contacts?limit=50",
        );
    });

    it("encodes the org id", () => {
        expect(listContactsPath("a/b")).toBe("/admin/v1/orgs/a%2Fb/contacts");
    });
});

describe("contacts client", () => {
    it("lists contacts with items, letters, total and sync state", async () => {
        server
            .respond("GET", "/admin/v1/orgs/org_1/contacts", {
                status: 200,
                body: {
                    items: [
                        {
                            id: "ct_1",
                            name: "Alice Novak",
                            letter: "A",
                            phone: "5511912345678",
                            avatar_version: null,
                            origins: [{ integration_id: "int_1", label: "Store", kind: "whatsapp" }],
                            last_contact_at: 1700000000000,
                        },
                    ],
                    letters: [{ letter: "A", count: 1, offset: 0 }],
                    total: 1,
                    sync: null,
                },
            })
            .install();

        const result = await listContacts("org_1");
        expect(result.total).toBe(1);
        expect(result.items[0]?.name).toBe("Alice Novak");
        expect(result.letters).toEqual([{ letter: "A", count: 1, offset: 0 }]);
        expect(result.sync ?? null).toBeNull();
    });

    it("lists sources", async () => {
        server
            .respond("GET", "/admin/v1/orgs/org_1/contacts/sources", {
                status: 200,
                body: {
                    items: [
                        {
                            integration_id: "int_1",
                            label: "Store",
                            kind: "whatsapp",
                            personal: false,
                            status: "active",
                            connection_state: "open",
                        },
                    ],
                },
            })
            .install();

        expect((await listContactSources("org_1"))[0]?.label).toBe("Store");
    });

    it("loads one contact detail", async () => {
        server
            .respond("GET", "/admin/v1/orgs/org_1/contacts/ct_1", {
                status: 200,
                body: {
                    id: "ct_1",
                    name: "Alice Novak",
                    letter: "A",
                    phone: "5511912345678",
                    details: { version: 1 },
                    details_at: 1700000000000,
                    first_contact_at: 1690000000000,
                    last_contact_at: 1700000000000,
                    updated_at: 1700000000000,
                    origins: [],
                    conversations: [],
                },
            })
            .install();

        expect((await getContact("org_1", "ct_1")).name).toBe("Alice Novak");
    });

    it("lists channels that can receive a new conversation", async () => {
        server
            .respond("GET", "/admin/v1/orgs/org_1/contacts/ct_1/channels", {
                status: 200,
                body: {
                    items: [
                        {
                            integration_id: "int_1",
                            label: "Store",
                            kind: "whatsapp",
                            personal: false,
                            status: "active",
                            connection_state: "open",
                            available: true,
                            open_conversation_id: null,
                            reason: null,
                        },
                    ],
                },
            })
            .install();

        expect((await listContactChannels("org_1", "ct_1"))[0]?.available).toBe(true);
    });

    it("requests sync and reports acceptance", async () => {
        let seenBody: unknown = null;
        server
            .respond("POST", "/admin/v1/orgs/org_1/contacts/sync", (call) => {
                seenBody = call.body;
                return { status: 202, body: { requested: true } };
            })
            .install();

        expect(await requestContactSync("org_1", "int_1")).toBe(true);
        expect(seenBody).toEqual({ integration_id: "int_1" });
    });

    it("starts a conversation with the idempotency key in the body", async () => {
        let seenBody: unknown = null;
        server
            .respond("POST", "/admin/v1/orgs/org_1/contacts/ct_1/conversations", (call) => {
                seenBody = call.body;
                return { status: 201, body: { conversation_id: "cv_1", message_id: "msg_1" } };
            })
            .install();

        const started = await startContactConversation("org_1", "ct_1", {
            integration_id: "int_1",
            text: "Hello, how are you?",
            client_message_id: "cm_1",
        });
        expect(started).toEqual({ conversation_id: "cv_1", message_id: "msg_1" });
        expect(seenBody).toEqual({
            integration_id: "int_1",
            text: "Hello, how are you?",
            client_message_id: "cm_1",
        });
    });

    it("refreshes the contact details through POST refresh", async () => {
        let method = "";
        server
            .respond("POST", "/admin/v1/orgs/org_1/contacts/ct_1/refresh", (call) => {
                method = call.method;
                return {
                    status: 200,
                    body: {
                        id: "ct_1",
                        name: "Alice Novak",
                        letter: "A",
                        phone: "5511912345678",
                        details: { version: 1, about: "New store" },
                        details_at: 1700000000001,
                        first_contact_at: 1690000000000,
                        last_contact_at: 1700000000000,
                        updated_at: 1700000000001,
                        origins: [],
                        conversations: [],
                    },
                };
            })
            .install();

        const refreshed = await refreshContact("org_1", "ct_1");
        expect(method).toBe("POST");
        expect(refreshed.updated_at).toBe(1700000000001);
    });
});

describe("contacts.changed", () => {
    it("parses org and channel scopes and rejects other events", () => {
        expect(parseContactsChanged({ kind: "contacts.changed", data: { scope: "org", integration_id: null } })).toEqual({
            scope: "org",
            integrationId: null,
        });
        expect(
            parseContactsChanged({ kind: "contacts.changed", data: { scope: "channel", integration_id: "int_1" } }),
        ).toEqual({ scope: "channel", integrationId: "int_1" });
        expect(parseContactsChanged({ kind: "message.created", data: { scope: "org" } })).toBeNull();
        expect(parseContactsChanged({ kind: "contacts.changed", data: {} })).toBeNull();
    });

    it("matches the org listing only to org events and a channel listing only to its channel", () => {
        expect(contactsChangedMatches({ scope: "org", integrationId: null }, null)).toBe(true);
        expect(contactsChangedMatches({ scope: "org", integrationId: null }, "int_1")).toBe(false);
        expect(contactsChangedMatches({ scope: "channel", integrationId: "int_1" }, "int_1")).toBe(true);
        expect(contactsChangedMatches({ scope: "channel", integrationId: "int_1" }, "int_2")).toBe(false);
        expect(contactsChangedMatches({ scope: "channel", integrationId: "int_1" }, null)).toBe(false);
    });
});
