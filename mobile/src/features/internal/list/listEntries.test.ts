import type { InternalNames } from "@console/components/internal/internalData";
import {
    entryCounts,
    entryInTab,
    entryUnread,
    filterEntriesBySearch,
    filterEntriesByTab,
    matchesInternalSearch,
    matchesPersonalSearch,
    mergeListEntries,
    personalEntryKey,
    personalOwnerName,
    personalRoute,
    internalEntryKey,
} from "./listEntries";
import { conversation, NOW, personalConversation } from "./testFixtures";

const NAMES: InternalNames = {
    "user:me": "Marina Souza",
    "user:leo": "Leo Mendes",
    "user:bia": "Bia Costa",
};

describe("listEntries", () => {
    it("merges team and personal entries by recent activity with an id tie-break", () => {
        const internalOld = conversation({
            id: "conv_old",
            last_message_at: NOW + 10,
            updated_at: NOW + 10,
        });
        const internalNew = conversation({
            id: "conv_new",
            last_message_at: NOW + 40,
            updated_at: NOW + 40,
        });
        const personalMid = personalConversation({
            id: "personal_mid",
            last_message: {
                text: "Hello",
                at: NOW + 20,
                origin: "client",
                author_name: null,
            },
            last_message_at: NOW + 999,
        });
        const personalTie = personalConversation({
            id: "a_tie",
            last_message_at: NOW + 30,
            updated_at: NOW + 30,
            last_message: {
                text: "Hello",
                at: NOW + 30,
                origin: "client",
                author_name: null,
            },
        });
        const internalTie = conversation({
            id: "b_tie",
            last_message_at: NOW + 30,
            updated_at: NOW + 30,
        });
        const merged = mergeListEntries(
            [internalOld, internalTie, internalNew],
            [personalMid, personalTie],
        );
        expect(merged.map((entry) => entry.key)).toEqual([
            "internal:conv_new",
            "personal:a_tie",
            "internal:b_tie",
            "personal:personal_mid",
            "internal:conv_old",
        ]);
        expect(merged[0]).toMatchObject({ kind: "internal", at: NOW + 40 });
        expect(merged[1]).toMatchObject({ kind: "personal", at: NOW + 30 });
        expect(merged[3]).toMatchObject({ kind: "personal", at: NOW + 20 });
    });

    it("falls back to the updated timestamp when a personal message has no timestamp", () => {
        const entry = mergeListEntries(
            [],
            [
                personalConversation({
                    id: "p",
                    last_message_at: null,
                    updated_at: NOW + 15,
                    last_message: undefined,
                }),
            ],
        )[0];
        expect(entry?.at).toBe(NOW + 15);
    });

    it("builds entry keys for both kinds", () => {
        expect(internalEntryKey("conv_1")).toBe("internal:conv_1");
        expect(personalEntryKey("conv_2")).toBe("personal:conv_2");
    });

    it("counts personal conversations in all and unread only and filters tabs", () => {
        const direct = conversation({ id: "conv_direct", unread: 2 });
        const group = conversation({ id: "conv_group", type: "group", unread: 0 });
        const personalUnread = personalConversation({ id: "p_unread", unread: 1 });
        const personalRead = personalConversation({ id: "p_read", unread: 0 });
        const entries = mergeListEntries(
            [direct, group],
            [personalUnread, personalRead],
        );
        const internalUnread = { conv_direct: 2, conv_group: 0 };
        expect(entryCounts(entries, internalUnread)).toEqual({
            all: 4,
            unread: 2,
            direct: 1,
            group: 1,
        });
        expect(
            filterEntriesByTab(entries, "direct", internalUnread).map((entry) => entry.key),
        ).toEqual(["internal:conv_direct"]);
        expect(
            filterEntriesByTab(entries, "group", internalUnread).map((entry) => entry.key),
        ).toEqual(["internal:conv_group"]);
        expect(
            filterEntriesByTab(entries, "unread", internalUnread)
                .map((entry) => entry.key)
                .sort(),
        ).toEqual(["internal:conv_direct", "personal:p_unread"]);
        const personalEntry = entries.find((entry) => entry.key === "personal:p_unread");
        expect(personalEntry).toBeDefined();
        expect(personalEntry === undefined ? -1 : entryUnread(personalEntry, internalUnread)).toBe(1);
        expect(personalEntry === undefined ? true : entryInTab(personalEntry, "direct", internalUnread)).toBe(false);
        expect(personalEntry === undefined ? true : entryInTab(personalEntry, "group", internalUnread)).toBe(false);
        expect(personalEntry === undefined ? false : entryInTab(personalEntry, "unread", internalUnread)).toBe(true);
    });

    it("searches personal rows by contact name, formatted phone and digits only", () => {
        const text = personalConversation({ id: "p_1", client_name: "Alex Rivera" });
        expect(matchesPersonalSearch(text, "alex")).toBe(true);
        expect(matchesPersonalSearch(text, "RIVERA")).toBe(true);
        expect(matchesPersonalSearch(text, "+55 (11) 99999-0000")).toBe(true);
        expect(matchesPersonalSearch(text, "(11) 99999")).toBe(true);
        expect(matchesPersonalSearch(text, "5511999990000")).toBe(true);
        expect(matchesPersonalSearch(text, "1199999")).toBe(true);
        expect(matchesPersonalSearch(text, "nobody")).toBe(false);
        expect(matchesPersonalSearch(text, "   ")).toBe(true);
        const noName = personalConversation({
            id: "p_2",
            client_name: null,
            external_peer: "5511988887777",
        });
        expect(matchesPersonalSearch(noName, "98888")).toBe(true);
        expect(matchesPersonalSearch(noName, "+55 (11) 98888-7777")).toBe(true);
    });

    it("keeps team search by title and participant names unchanged", () => {
        const group = conversation({ id: "conv_g", title: "Reception shift", type: "group" });
        const direct = conversation({ id: "conv_d" });
        const titleOf = (item: typeof group) => item.title ?? item.id;
        expect(matchesInternalSearch(group, "reception", titleOf, NAMES)).toBe(true);
        expect(matchesInternalSearch(direct, "leo mendes", titleOf, NAMES)).toBe(true);
        expect(matchesInternalSearch(direct, "alex", titleOf, NAMES)).toBe(false);
        const entries = mergeListEntries(
            [group, direct],
            [personalConversation({ id: "p_1", client_name: "Alex Rivera" })],
        );
        expect(
            filterEntriesBySearch(entries, "alex", titleOf, NAMES).map((entry) => entry.key),
        ).toEqual(["personal:p_1"]);
        expect(
            filterEntriesBySearch(entries, "reception", titleOf, NAMES).map((entry) => entry.key),
        ).toEqual(["internal:conv_g"]);
    });

    it("orders the owner name from the session, known names and the people list", () => {
        const owned = personalConversation({ id: "p_1", channel_owner_actor_id: "user:me" });
        const known = personalConversation({ id: "p_2", channel_owner_actor_id: "user:leo" });
        const fromPeople = personalConversation({
            id: "p_3",
            channel_owner_actor_id: "user:ana",
            agent_id: null,
        });
        const withoutOwner = personalConversation({
            id: "p_4",
            channel_owner_actor_id: null,
        });
        const agentSet = personalConversation({
            id: "p_5",
            channel_owner_actor_id: "user:ana",
            agent_id: "agent_9",
        });
        const people = [
            { actorId: "user:leo", name: "Leo From People" },
            { actorId: "user:ana", name: "Ana Owner" },
        ];
        expect(personalOwnerName(owned, "user:me", "Marina Souza", NAMES, people)).toBe(
            "Marina Souza",
        );
        expect(personalOwnerName(owned, "me", "Marina Souza", NAMES, people)).toBe(
            "Marina Souza",
        );
        expect(personalOwnerName(known, "user:me", "Marina Souza", NAMES, people)).toBe(
            "Leo Mendes",
        );
        expect(personalOwnerName(fromPeople, "user:me", "Marina Souza", NAMES, people)).toBe(
            "Ana Owner",
        );
        expect(personalOwnerName(agentSet, "user:me", "Marina Souza", NAMES, people)).toBe(
            "Ana Owner",
        );
        expect(personalOwnerName(withoutOwner, "user:me", "Marina Souza", NAMES, people)).toBe(
            "",
        );
        expect(personalOwnerName(fromPeople, "user:me", "Marina Souza", {}, [])).toBe("");
        expect(personalOwnerName(owned, "user:me", "  ", {}, [])).toBe("");
    });

    it("builds the shared personal route", () => {
        expect(personalRoute("org 1", "conv/2")).toBe(
            "/orgs/org%201/internal/line/conv%2F2",
        );
    });
});
