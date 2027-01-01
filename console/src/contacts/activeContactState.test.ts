import { describe, expect, it } from "vitest";
import { ApiError } from "../api/client";
import {
    ACTIVE_CONTACT_ERROR_CODES,
    type ActiveContactCheckResult,
    type ActiveContactExisting,
    type ActiveContactSection,
} from "../api/activeContact";
import { enUS, ptBR } from "../i18n/catalog";
import {
    ACTIVE_CONTACT_ERROR_COPY,
    ACTIVE_CONTACT_LOCAL_ERROR_COPY,
    activeContactApiTarget,
    activeContactAssistant,
    activeContactCanSubmit,
    activeContactCheckResult,
    activeContactErrorFrom,
    activeContactExisting,
    activeContactIncompleteError,
    activeContactPhoneE164,
    activeContactPhoneText,
    activeContactReducer,
    activeContactSelectionFromItem,
    activeContactSelectionTarget,
    activeContactTargetKey,
    buildActiveContactCheckBody,
    buildActiveContactOpenBody,
    initialActiveContactState,
    mergeActiveContactSections,
    type ActiveContactAction,
    type ActiveContactState,
} from "./activeContactState";
import { DEFAULT_PHONE_COUNTRY, findPhoneCountryByIso2 } from "./phoneCountries";

function preview(overrides: Partial<ActiveContactCheckResult> = {}): ActiveContactCheckResult {
    return {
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
        ...overrides,
    };
}

function existingConversation(overrides: Partial<ActiveContactExisting> = {}): ActiveContactExisting {
    return {
        conversation_id: "conv_1",
        scope: "company",
        version: 7,
        status: "transferred",
        department: { id: "dep_1", name: "Sales" },
        attended_by: { kind: "human", name: "Bruno" },
        ...overrides,
    };
}

function apply(state: ActiveContactState, ...actions: ActiveContactAction[]): ActiveContactState {
    return actions.reduce(activeContactReducer, state);
}

function contactTarget(id: string, name: string): ActiveContactAction {
    return {
        type: "selectTarget",
        target: { kind: "contact", id, name, phone: null, avatarUrl: null },
    };
}

function section(source: string, items: ActiveContactSection["items"], cursor: string | null = null): ActiveContactSection {
    return { source, label: source, items, next_cursor: cursor };
}

function item(id: string, name: string): ActiveContactSection["items"][number] {
    return {
        target: { kind: "contact", id },
        name,
        phone: null,
        avatar_url: null,
        origins: [],
    };
}

function catalogText(catalog: { activeContact: Record<string, string> }, key: string): string {
    const prefix = "activeContact.";
    if (!key.startsWith(prefix)) return "";
    return catalog.activeContact[key.slice(prefix.length)] ?? "";
}

describe("active contact state defaults", () => {
    it("starts personal, off assistant, reopen choice and idle", () => {
        const state = initialActiveContactState();

        expect(state.target).toBeNull();
        expect(state.destination).toEqual({ kind: "personal" });
        expect(state.withAssistant).toBe(false);
        expect(state.existingChoice).toBe("reopen");
        expect(state.check).toEqual({ status: "idle", requestId: 0 });
        expect(state.search.status).toBe("idle");
        expect(state.phone.country).toEqual(DEFAULT_PHONE_COUNTRY);
        expect(state.phone.nationalDigits).toBe("");
    });

    it("selects a contact and columns from list items", () => {
        const initial = initialActiveContactState();
        const mapped = activeContactSelectionTarget(
            {
                kind: "channel_contact",
                id: "cc_1",
                name: "Alice",
                phone: "+5511900000000",
                originLabel: "WhatsApp",
            },
            initial.phone,
        );
        expect(mapped.target).toEqual({
            kind: "channel_contact",
            id: "cc_1",
            name: "Alice",
            phone: "+5511900000000",
            avatarUrl: null,
            originLabel: "WhatsApp",
        });
        expect(
            activeContactSelectionFromItem({
                target: { kind: "contact", id: "ct_1" },
                name: "Alice",
                phone: null,
                avatar_url: null,
                origins: [{ kind: "whatsapp", label: "Store" }],
            }),
        ).toEqual({
            kind: "contact",
            id: "ct_1",
            name: "Alice",
            phone: null,
            avatarUrl: null,
        });
    });
});

describe("active contact phone state", () => {
    it("formats the national mask and builds an E.164 number only when complete", () => {
        const state = apply(
            initialActiveContactState(),
            { type: "selectTarget", target: { kind: "phone" } },
            { type: "setPhone", country: DEFAULT_PHONE_COUNTRY, nationalDigits: "11912345678" },
        );

        expect(activeContactPhoneText(state.phone)).toBe("(11) 91234-5678");
        expect(activeContactPhoneE164(state.phone)).toBe("+5511912345678");
        expect(buildActiveContactCheckBody(state)?.target).toEqual({
            kind: "phone",
            phone: "+5511912345678",
        });
    });

    it("returns no E.164 number for an incomplete phone", () => {
        const state = apply(
            initialActiveContactState(),
            { type: "selectTarget", target: { kind: "phone" } },
            { type: "setPhone", country: DEFAULT_PHONE_COUNTRY, nationalDigits: "1191234" },
        );

        expect(activeContactPhoneE164(state.phone)).toBeNull();
        expect(buildActiveContactCheckBody(state)).toBeNull();
        expect(activeContactCanSubmit(state)).toBe(false);
    });

    it("strips non-digits and bounds the number by the country mask", () => {
        const state = apply(
            initialActiveContactState(),
            { type: "selectTarget", target: { kind: "phone" } },
            {
                type: "setPhone",
                country: findPhoneCountryByIso2("US") ?? DEFAULT_PHONE_COUNTRY,
                nationalDigits: " (415) 555-0100 999",
            },
        );

        expect(state.phone.nationalDigits).toBe("4155550100");
    });

    it("change of number invalidates the ready check and the existing conversation", () => {
        let state = apply(
            initialActiveContactState(),
            { type: "selectTarget", target: { kind: "phone" } },
            { type: "setPhone", country: DEFAULT_PHONE_COUNTRY, nationalDigits: "11912345678" },
        );
        const key = activeContactTargetKey(state);
        state = apply(
            state,
            { type: "checkStarted", requestId: 3, targetKey: key },
            {
                type: "checkSucceeded",
                requestId: 3,
                targetKey: key,
                result: preview({ existing: existingConversation(), suggested: "reopen" }),
            },
        );
        expect(activeContactExisting(state)?.version).toBe(7);

        state = apply(state, {
            type: "setPhone",
            country: DEFAULT_PHONE_COUNTRY,
            nationalDigits: "11912345679",
        });

        expect(state.check).toEqual({ status: "idle", requestId: 0 });
        expect(activeContactExisting(state)).toBeNull();
        expect(state.existingChoice).toBe("reopen");
        expect(state.changed).toBe(false);
        expect(activeContactTargetKey(state)).toBe("phone:BR:11912345679");
        expect(buildActiveContactOpenBody(state)?.expected_version).toBeUndefined();
    });

    it("discards a check response that arrives after the number changed", () => {
        let state = apply(
            initialActiveContactState(),
            { type: "selectTarget", target: { kind: "phone" } },
            { type: "setPhone", country: DEFAULT_PHONE_COUNTRY, nationalDigits: "11912345678" },
        );
        const key = activeContactTargetKey(state);
        state = apply(state, { type: "checkStarted", requestId: 1, targetKey: key });
        state = apply(state, {
            type: "setPhone",
            country: DEFAULT_PHONE_COUNTRY,
            nationalDigits: "11912345679",
        });
        state = apply(state, {
            type: "checkSucceeded",
            requestId: 1,
            targetKey: key,
            result: preview({ contact: { name: "Old", phone: "+5511912345678", avatar_url: null } }),
        });

        expect(state.check).toEqual({ status: "idle", requestId: 0 });
        expect(activeContactCheckResult(state)).toBeNull();
    });
});

describe("active contact check races", () => {
    it("drops the late response of a previous target", () => {
        let state = apply(initialActiveContactState(), contactTarget("ct_old", "Old"));
        const oldKey = activeContactTargetKey(state);
        state = apply(state, { type: "checkStarted", requestId: 1, targetKey: oldKey });

        state = apply(state, contactTarget("ct_new", "New"));
        const newKey = activeContactTargetKey(state);
        state = apply(
            state,
            { type: "checkStarted", requestId: 2, targetKey: newKey },
            {
                type: "checkSucceeded",
                requestId: 2,
                targetKey: newKey,
                result: preview({ contact: { name: "New", phone: null, avatar_url: null } }),
            },
        );
        state = apply(state, {
            type: "checkSucceeded",
            requestId: 1,
            targetKey: oldKey,
            result: preview({ contact: { name: "Old", phone: null, avatar_url: null } }),
        });

        expect(activeContactCheckResult(state)?.contact.name).toBe("New");
        expect(state.check).toMatchObject({ status: "ready", requestId: 2, targetKey: newKey });
    });

    it("ignores an older request for the same target when a newer check is active", () => {
        let state = apply(initialActiveContactState(), contactTarget("ct_1", "Alice"));
        const key = activeContactTargetKey(state);
        state = apply(
            state,
            { type: "checkStarted", requestId: 1, targetKey: key },
            { type: "checkStarted", requestId: 2, targetKey: key },
            {
                type: "checkSucceeded",
                requestId: 1,
                targetKey: key,
                result: preview({ contact: { name: "Stale", phone: null, avatar_url: null } }),
            },
        );
        expect(state.check).toMatchObject({ status: "checking", requestId: 2 });

        state = apply(state, {
            type: "checkSucceeded",
            requestId: 2,
            targetKey: key,
            result: preview({ contact: { name: "Fresh", phone: null, avatar_url: null } }),
        });
        expect(activeContactCheckResult(state)?.contact.name).toBe("Fresh");
    });

    it("drops a failed response from a previous target", () => {
        let state = apply(initialActiveContactState(), contactTarget("ct_old", "Old"));
        const oldKey = activeContactTargetKey(state);
        state = apply(state, { type: "checkStarted", requestId: 1, targetKey: oldKey });
        state = apply(state, contactTarget("ct_new", "New"));
        state = apply(state, {
            type: "checkFailed",
            requestId: 1,
            targetKey: oldKey,
            error: activeContactIncompleteError(),
        });

        expect(state.check).toEqual({ status: "idle", requestId: 0 });
    });

    it("drops an older search response after the query changes", () => {
        let state = apply(initialActiveContactState(), { type: "setQuery", query: "old" });
        state = apply(state, { type: "searchStarted", requestId: 1, query: "old" });
        state = apply(state, { type: "setQuery", query: "new" });
        state = apply(state, { type: "searchStarted", requestId: 2, query: "new" });
        state = apply(state, {
            type: "searchSucceeded",
            requestId: 1,
            query: "old",
            sections: [section("org", [item("ct_old", "Old")])],
        });
        expect(state.search.sections).toEqual([]);

        state = apply(state, {
            type: "searchSucceeded",
            requestId: 2,
            query: "new",
            sections: [section("org", [item("ct_new", "New")])],
        });
        expect(state.search.sections[0]?.items[0]?.name).toBe("New");
    });

    it("ignores a search result for the same query with an older request id", () => {
        let state = apply(initialActiveContactState(), { type: "setQuery", query: "ana" });
        state = apply(
            state,
            { type: "searchStarted", requestId: 1, query: "ana" },
            { type: "searchStarted", requestId: 2, query: "ana" },
            {
                type: "searchSucceeded",
                requestId: 1,
                query: "ana",
                sections: [section("org", [item("ct_old", "Old")])],
            },
        );
        expect(state.search.status).toBe("loading");

        state = apply(state, {
            type: "searchSucceeded",
            requestId: 2,
            query: "ana",
            sections: [section("org", [item("ct_new", "New")])],
        });
        expect(state.search.sections[0]?.items[0]?.name).toBe("New");
    });
});

describe("active contact check results", () => {
    it("selects the recommended line when none was chosen", () => {
        let state = apply(initialActiveContactState(), contactTarget("ct_1", "Alice"));
        const key = activeContactTargetKey(state);
        state = apply(
            state,
            { type: "checkStarted", requestId: 1, targetKey: key },
            {
                type: "checkSucceeded",
                requestId: 1,
                targetKey: key,
                result: preview({
                    channels: [
                        {
                            integration_id: "int_a",
                            label: "A",
                            personal_line: false,
                            selected: false,
                        },
                        {
                            integration_id: "int_b",
                            label: "B",
                            personal_line: true,
                            selected: true,
                        },
                    ],
                }),
            },
        );

        expect(state.integrationId).toBe("int_b");
        expect(buildActiveContactCheckBody(state)?.integration_id).toBe("int_b");
    });

    it("keeps a chosen line when it is still offered", () => {
        let state = apply(
            initialActiveContactState(),
            contactTarget("ct_1", "Alice"),
            { type: "setIntegration", integrationId: "int_a" },
        );
        const key = activeContactTargetKey(state);
        state = apply(
            state,
            { type: "checkStarted", requestId: 1, targetKey: key },
            {
                type: "checkSucceeded",
                requestId: 1,
                targetKey: key,
                result: preview({
                    channels: [
                        {
                            integration_id: "int_a",
                            label: "A",
                            personal_line: false,
                            selected: false,
                        },
                        {
                            integration_id: "int_b",
                            label: "B",
                            personal_line: false,
                            selected: true,
                        },
                    ],
                }),
            },
        );

        expect(state.integrationId).toBe("int_a");
    });

    it("falls back to the recommended line when the chosen line disappeared", () => {
        let state = apply(
            initialActiveContactState(),
            contactTarget("ct_1", "Alice"),
            { type: "setIntegration", integrationId: "int_gone" },
        );
        const key = activeContactTargetKey(state);
        state = apply(
            state,
            { type: "checkStarted", requestId: 1, targetKey: key },
            {
                type: "checkSucceeded",
                requestId: 1,
                targetKey: key,
                result: preview(),
            },
        );

        expect(state.integrationId).toBe("int_1");
    });

    it("keeps the assistant only for a department with an active assistant", () => {
        let state = apply(initialActiveContactState(), contactTarget("ct_1", "Alice"));
        state = apply(state, {
            type: "setDestination",
            destination: { kind: "department", departmentId: "dep_1", departmentName: "Sales" },
        });
        state = apply(state, { type: "setWithAssistant", enabled: true });
        expect(state.withAssistant).toBe(true);

        const key = activeContactTargetKey(state);
        state = apply(
            state,
            { type: "checkStarted", requestId: 1, targetKey: key },
            {
                type: "checkSucceeded",
                requestId: 1,
                targetKey: key,
                result: preview({ assistant: null }),
            },
        );
        expect(state.withAssistant).toBe(false);
    });

    it("enables the assistant when the department preview has one", () => {
        let state = apply(initialActiveContactState(), contactTarget("ct_1", "Alice"));
        state = apply(state, {
            type: "setDestination",
            destination: { kind: "department", departmentId: "dep_1", departmentName: "Sales" },
        });
        state = apply(state, { type: "setWithAssistant", enabled: true });
        const key = activeContactTargetKey(state);
        state = apply(
            state,
            { type: "checkStarted", requestId: 1, targetKey: key },
            {
                type: "checkSucceeded",
                requestId: 1,
                targetKey: key,
                result: preview({ assistant: { agent_id: "agt_1", name: "Assistant" } }),
            },
        );

        expect(state.withAssistant).toBe(true);
        expect(activeContactAssistant(state)?.name).toBe("Assistant");
        expect(buildActiveContactOpenBody(state)?.with_assistant).toBe(true);
    });

    it("turns the assistant off for a personal conversation and refuses to turn it on", () => {
        let state = apply(initialActiveContactState(), contactTarget("ct_1", "Alice"));
        state = apply(state, {
            type: "setDestination",
            destination: { kind: "department", departmentId: "dep_1", departmentName: "Sales" },
        });
        state = apply(state, { type: "setWithAssistant", enabled: true });
        state = apply(state, { type: "setDestination", destination: { kind: "personal" } });

        expect(state.withAssistant).toBe(false);
        expect(apply(state, { type: "setWithAssistant", enabled: true }).withAssistant).toBe(false);
    });

    it("refuses to choose a separate personal conversation for a department", () => {
        let state = apply(initialActiveContactState(), contactTarget("ct_1", "Alice"));
        state = apply(state, {
            type: "setDestination",
            destination: { kind: "department", departmentId: "dep_1", departmentName: "Sales" },
        });

        expect(apply(state, { type: "setExistingChoice", choice: "separate" }).existingChoice).toBe(
            "reopen",
        );
    });

    it("builds the open body with the expected version for a company takeover", () => {
        let state = apply(initialActiveContactState(), contactTarget("ct_1", "Alice"));
        const key = activeContactTargetKey(state);
        state = apply(
            state,
            { type: "checkStarted", requestId: 1, targetKey: key },
            {
                type: "checkSucceeded",
                requestId: 1,
                targetKey: key,
                result: preview({ existing: existingConversation(), suggested: "reopen" }),
            },
        );

        expect(buildActiveContactOpenBody(state)).toEqual({
            target: { kind: "contact", id: "ct_1" },
            integration_id: "int_1",
            destination: { kind: "personal" },
            existing: "reopen",
            expected_version: 7,
            with_assistant: false,
        });
    });

    it("omits the expected version for a separate personal conversation", () => {
        let state = apply(initialActiveContactState(), contactTarget("ct_1", "Alice"));
        const key = activeContactTargetKey(state);
        state = apply(
            state,
            { type: "checkStarted", requestId: 1, targetKey: key },
            {
                type: "checkSucceeded",
                requestId: 1,
                targetKey: key,
                result: preview({ existing: existingConversation(), suggested: "reopen" }),
            },
            { type: "setExistingChoice", choice: "separate" },
        );

        const body = buildActiveContactOpenBody(state);
        expect(body?.existing).toBe("separate");
        expect(body?.expected_version).toBeUndefined();
    });

    it("updates the existing card and requires a new confirmation when the conversation changed", () => {
        let state = apply(initialActiveContactState(), contactTarget("ct_1", "Alice"));
        const key = activeContactTargetKey(state);
        state = apply(
            state,
            { type: "checkStarted", requestId: 1, targetKey: key },
            {
                type: "checkSucceeded",
                requestId: 1,
                targetKey: key,
                result: preview({ existing: existingConversation(), suggested: "reopen" }),
            },
            { type: "openStarted", requestId: 4, targetKey: key },
        );
        const changed = existingConversation({
            conversation_id: "conv_1",
            version: 9,
            status: "transferred",
            department: { id: "dep_2", name: "Support" },
            attended_by: { kind: "human", name: "Ana" },
        });
        const error = activeContactErrorFrom(
            new ApiError(409, "conversation_changed", "changed", { existing: changed }),
            "open",
        );
        state = apply(state, {
            type: "conversationChanged",
            requestId: 4,
            targetKey: key,
            error,
            existing: changed,
        });

        expect(state.changed).toBe(true);
        expect(state.opening).toBe(false);
        expect(state.openError?.code).toBe("conversation_changed");
        expect(activeContactExisting(state)).toEqual(changed);
        expect(buildActiveContactOpenBody(state)?.expected_version).toBe(9);
    });
});

describe("active contact picker search", () => {
    it("replaces on a new query and appends later pages without duplicates", () => {
        let state = apply(initialActiveContactState(), { type: "setQuery", query: "a" });
        state = apply(state, { type: "searchStarted", requestId: 1, query: "a" });
        state = apply(state, {
            type: "searchSucceeded",
            requestId: 1,
            query: "a",
            sections: [
                section("org", [item("ct_1", "Alice")], "cursor_1"),
                section("int_1", [item("cc_1", "Amanda")], null),
            ],
        });

        state = apply(state, { type: "moreStarted", requestId: 2, query: "a", source: "org" });
        expect(state.search.loadingMore).toBe(true);
        state = apply(state, {
            type: "moreSucceeded",
            requestId: 2,
            query: "a",
            source: "org",
            sections: [section("org", [item("ct_1", "Alice"), item("ct_2", "Ana")], null)],
        });

        expect(state.search.loadingMore).toBe(false);
        expect(state.search.sections[0]?.items.map((entry) => entry.name)).toEqual([
            "Alice",
            "Ana",
        ]);
        expect(state.search.sections[0]?.next_cursor).toBeNull();
        expect(state.search.sections[1]?.items[0]?.name).toBe("Amanda");
    });

    it("drops an older load-more response after a new query", () => {
        let state = apply(initialActiveContactState(), { type: "setQuery", query: "a" });
        state = apply(
            state,
            { type: "searchStarted", requestId: 1, query: "a" },
            {
                type: "searchSucceeded",
                requestId: 1,
                query: "a",
                sections: [section("org", [item("ct_1", "Alice")], "cursor_1")],
            },
            { type: "moreStarted", requestId: 2, query: "a", source: "org" },
            { type: "setQuery", query: "b" },
            { type: "searchStarted", requestId: 3, query: "b" },
        );
        state = apply(state, {
            type: "moreSucceeded",
            requestId: 2,
            query: "a",
            source: "org",
            sections: [section("org", [item("ct_2", "Ana")], null)],
        });

        expect(state.search.sections).toEqual([]);
        expect(state.search.status).toBe("loading");
        expect(state.search.loadingMore).toBe(false);
    });

    it("keeps the loaded sections when load more fails", () => {
        let state = apply(initialActiveContactState(), { type: "setQuery", query: "a" });
        state = apply(
            state,
            { type: "searchStarted", requestId: 1, query: "a" },
            {
                type: "searchSucceeded",
                requestId: 1,
                query: "a",
                sections: [section("org", [item("ct_1", "Alice")], "cursor_1")],
            },
            { type: "moreStarted", requestId: 2, query: "a", source: "org" },
            { type: "moreFailed", requestId: 2, query: "a", source: "org", error: "offline" },
        );

        expect(state.search.sections[0]?.items).toHaveLength(1);
        expect(state.search.loadingMore).toBe(false);
        expect(state.search.moreError).toBe("offline");
    });

    it("fails the search and keeps the error", () => {
        let state = apply(initialActiveContactState(), { type: "setQuery", query: "a" });
        state = apply(
            state,
            { type: "searchStarted", requestId: 1, query: "a" },
            { type: "searchFailed", requestId: 1, query: "a", error: "offline" },
        );

        expect(state.search.status).toBe("error");
        expect(state.search.error).toBe("offline");
    });

    it("merges sections by source and keeps labels when the next page omits them", () => {
        const merged = mergeActiveContactSections(
            [{ source: "org", label: "Company contacts", items: [item("ct_1", "Alice")], next_cursor: "c1" }],
            [{ source: "org", label: "", items: [item("ct_2", "Ana")], next_cursor: null }],
        );

        expect(merged[0]?.label).toBe("Company contacts");
        expect(merged[0]?.items.map((entry) => entry.target.id)).toEqual(["ct_1", "ct_2"]);
    });
});

describe("active contact error copy", () => {
    it("maps every contract error code to a pt-BR and en-US text", () => {
        for (const code of ACTIVE_CONTACT_ERROR_CODES) {
            const copy = ACTIVE_CONTACT_ERROR_COPY[code];
            expect(catalogText(ptBR, copy.titleKey), code).not.toBe("");
            expect(catalogText(enUS, copy.titleKey), code).not.toBe("");
            if (copy.bodyKey !== null) {
                expect(catalogText(ptBR, copy.bodyKey)).not.toBe("");
                expect(catalogText(enUS, copy.bodyKey)).not.toBe("");
            }
            if (copy.bodyNoAccessKey !== null) {
                expect(catalogText(ptBR, copy.bodyNoAccessKey)).not.toBe("");
                expect(catalogText(enUS, copy.bodyNoAccessKey)).not.toBe("");
            }
            if (copy.actionKey !== null) {
                expect(catalogText(ptBR, copy.actionKey)).not.toBe("");
                expect(catalogText(enUS, copy.actionKey)).not.toBe("");
            }
        }
    });

    it("maps the local errors to translated texts in both locales", () => {
        for (const copy of Object.values(ACTIVE_CONTACT_LOCAL_ERROR_COPY)) {
            expect(catalogText(ptBR, copy.titleKey)).not.toBe("");
            expect(catalogText(enUS, copy.titleKey)).not.toBe("");
        }
    });

    it("keeps every 2.3 code distinct and localized", () => {
        const keys = ACTIVE_CONTACT_ERROR_CODES.map((code) => ACTIVE_CONTACT_ERROR_COPY[code].titleKey);
        expect(new Set(keys).size).toBe(ACTIVE_CONTACT_ERROR_CODES.length);
    });

    it("recognizes the server codes through ApiError", () => {
        for (const code of ACTIVE_CONTACT_ERROR_CODES) {
            const error = activeContactErrorFrom(new ApiError(409, code, code, null), "check");
            expect(error.code).toBe(code);
            expect(error.titleKey).toBe(ACTIVE_CONTACT_ERROR_COPY[code].titleKey);
        }
    });

    it("turns a technical check failure into check unavailable and never invalid", () => {
        const error = activeContactErrorFrom(new ApiError(0, "network", "offline"), "check");

        expect(error.code).toBe("channel_check_failed");
        expect(error.titleKey).toBe("activeContact.errorCheckUnavailable");
    });

    it("maps unknown open failures to generic and keeps forbidden and not found", () => {
        expect(activeContactErrorFrom(new ApiError(500, "http_500", "boom"), "open").code).toBe(
            "generic",
        );
        expect(activeContactErrorFrom(new ApiError(403, "forbidden", "no"), "open").code).toBe(
            "forbidden",
        );
        expect(activeContactErrorFrom(new ApiError(404, "not_found", "missing"), "open").code).toBe(
            "not_found",
        );
    });

    it("carries the disconnected integration id and the changed existing card", () => {
        const disconnected = activeContactErrorFrom(
            new ApiError(409, "channel_disconnected", "disconnected", { integration_id: "int_9" }),
            "check",
        );
        expect(disconnected.integrationId).toBe("int_9");
        expect(disconnected.actionKey).toBe("activeContact.chooseAnotherLine");

        const changed = existingConversation({ version: 11 });
        const changedError = activeContactErrorFrom(
            new ApiError(409, "conversation_changed", "changed", { existing: changed }),
            "open",
        );
        expect(changedError.existing).toEqual(changed);
        expect(changedError.bodyKey).toBe("activeContact.existingChangedBody");
    });
});

describe("active contact submit guards", () => {
    it("refuses a target without a person or with an incomplete phone", () => {
        expect(activeContactCanSubmit(initialActiveContactState())).toBe(false);
        const state = apply(
            initialActiveContactState(),
            { type: "selectTarget", target: { kind: "phone" } },
        );
        expect(activeContactApiTarget(state)).toBeNull();
        expect(activeContactCanSubmit(state)).toBe(false);
        expect(activeContactCanSubmit(apply(state, { type: "selectTarget", target: { kind: "colleague", actorId: "user:1", name: "Ana", existingDirect: false } }))).toBe(true);
    });

    it("clears the error state when a new local error is raised", () => {
        let state = apply(initialActiveContactState(), contactTarget("ct_1", "Alice"));
        state = apply(state, { type: "localError", error: activeContactIncompleteError() });

        expect(activeContactCheckResult(state)).toBeNull();
        expect(state.check).toMatchObject({ status: "error" });
        expect(activeContactCanSubmit(state)).toBe(true);
    });
});
