import { describe, expect, it } from "vitest";
import type { OrgEvent } from "../../api/events";
import type { InternalConversation, InternalMessage } from "../../api/internalChat";
import {
    actorLabel,
    conversationTitle,
    isInternalEvent,
    mergeMessages,
    namesFromMessages,
    participantChange,
    previewFromMessages,
    previewsFromConversations,
    shortActorId,
    systemEventsFor,
    unreadAfterInternalMessage,
} from "./internalData";

function conversation(overrides: Partial<InternalConversation> = {}): InternalConversation {
    return {
        id: "conv_1",
        org_id: "org_1",
        channel: "internal",
        title: null,
        type: "direct",
        created_by: "user:me",
        participants: [
            { actor_id: "user:me", role: "creator", added_at: 1 },
            { actor_id: "user:leo", role: "member", added_at: 2 },
        ],
        created_at: 1,
        updated_at: 2,
        last_message_at: null,
        ...overrides,
    };
}

function message(overrides: Partial<InternalMessage> = {}): InternalMessage {
    return {
        id: "msg_1",
        org_id: "org_1",
        conversation_id: "conv_1",
        channel: "internal",
        author_id: "user:leo",
        author_name: "Leo Mendes",
        text: "Hello",
        created_at: 10,
        ...overrides,
    };
}

function event(
    id: number,
    kind: string,
    data: Record<string, unknown>,
    conversationId: string | null = "conv_1",
): OrgEvent {
    return { id, kind, conversationId, data };
}

describe("internalData", () => {
    it("shortens an actor id and prefers the known author name", () => {
        expect(shortActorId("user:abcdefghijkl")).toBe("abcdefgh…");
        expect(shortActorId("user:leo")).toBe("leo");
        expect(shortActorId("")).toBe("?");
        expect(actorLabel("user:abcdefghijkl", {})).toBe("abcdefgh…");
        expect(actorLabel("user:abcdefghijkl", { "user:abcdefghijkl": "Bia Costa" })).toBe(
            "Bia Costa",
        );
    });

    it("titles a direct conversation with the other participant and a group with its name", () => {
        expect(conversationTitle(conversation(), {}, "user:me", "Group")).toBe("leo");
        const group = conversation({
            type: "group",
            title: "Reception shift",
            participants: [
                { actor_id: "user:me", role: "creator", added_at: 1 },
                { actor_id: "user:leo", role: "member", added_at: 2 },
                { actor_id: "user:bia", role: "member", added_at: 3 },
            ],
        });
        expect(conversationTitle(group, {}, "user:me", "Group")).toBe("Reception shift");
        expect(conversationTitle({ ...group, title: null }, {}, "user:me", "Group")).toBe("Group");
    });

    it("merges messages by id, orders them and keeps the last preview", () => {
        const merged = mergeMessages(
            [message({ id: "msg_b", created_at: 20, text: "second" })],
            [
                message({ id: "msg_a", created_at: 10, text: "first" }),
                message({ id: "msg_b", created_at: 20, text: "second, edited" }),
            ],
        );
        expect(merged.map((item) => item.id)).toEqual(["msg_a", "msg_b"]);
        expect(merged[1]?.text).toBe("second, edited");
        expect(previewFromMessages(merged)).toEqual({ author: "user:leo", text: "second, edited" });
        expect(previewFromMessages([])).toBeNull();
    });

    it("seeds the list previews from the last message", () => {
        const previewed = conversation({
            id: "conv_last",
            last_message: {
                id: "msg_9",
                author_id: "user:leo",
                author_name: "Leo Mendes",
                text: "On my way",
                created_at: 30,
            },
        });
        expect(
            previewsFromConversations([previewed, conversation({ id: "conv_empty" })]),
        ).toEqual({
            conv_last: { author: "user:leo", authorName: "Leo Mendes", text: "On my way" },
        });
        expect(previewsFromConversations([conversation({ last_message: null })])).toEqual({});
    });

    it("learns the author names from the messages", () => {
        const names = namesFromMessages({}, [message()]);
        expect(names).toEqual({ "user:leo": "Leo Mendes" });
        expect(namesFromMessages(names, [message()])).toBe(names);
    });

    it("counts unread only for an internal message that is not mine nor open", () => {
        const inbound = event(1, "message.created", {
            channel: "internal",
            author_id: "user:leo",
            author_name: "Leo Mendes",
        });
        expect(isInternalEvent(inbound)).toBe(true);
        expect(unreadAfterInternalMessage({}, inbound, null, "user:me")).toEqual({ conv_1: 1 });
        expect(unreadAfterInternalMessage({}, inbound, "conv_1", "user:me")).toEqual({});
        const mine = event(2, "message.created", { channel: "internal", author_id: "user:me" });
        expect(unreadAfterInternalMessage({}, mine, null, "user:me")).toEqual({});
        expect(unreadAfterInternalMessage({}, event(3, "read.updated", {}), null, "user:me")).toEqual(
            {},
        );
    });

    it("derives added, removed and left participants from the event payload", () => {
        const added = participantChange(["user:me"], {
            participants: ["user:me", "user:leo"],
            actor_id: "user:me",
        });
        expect(added).toEqual({
            actorId: "user:me",
            added: ["user:leo"],
            removed: [],
            left: [],
        });

        const removed = participantChange(["user:me", "user:leo"], {
            participants: ["user:me"],
            actor_id: "user:me",
            removed_id: "user:leo",
        });
        expect(removed?.removed).toEqual(["user:leo"]);
        expect(removed?.left).toEqual([]);

        const left = participantChange(["user:me", "user:leo"], {
            participants: ["user:me"],
            actor_id: "user:leo",
        });
        expect(left?.left).toEqual(["user:leo"]);
        expect(participantChange(["user:me"], {})).toBeNull();
    });

    it("turns a participant change into system events", () => {
        const events = systemEventsFor(
            { actorId: "user:me", added: [], removed: ["user:leo"], left: [] },
            100,
            "event-9",
        );
        expect(events).toEqual([
            {
                key: "event-9:removed:user:leo:0",
                at: 100,
                kind: "removed",
                actorId: "user:me",
                memberId: "user:leo",
            },
        ]);
    });
});
