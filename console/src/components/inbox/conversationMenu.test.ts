import { describe, expect, it } from "vitest";
import type { InboxConversation } from "../../api/inbox";
import { conversationAbilities, type ConversationAbilities } from "./conversationData";
import { conversationMenuActions } from "./conversationMenu";

const ACTOR = "actor_1";

function conversation(overrides: Partial<InboxConversation> = {}): InboxConversation {
    return {
        id: "conv_1",
        org_id: "org_1",
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        client_name: "Ana Paula",
        agent_name: "Bia",
        summary: null,
        target_department_id: null,
        assignee_id: null,
        version: 3,
        created_at: 1,
        updated_at: 2,
        last_message_at: 2,
        unread: 0,
        ...overrides,
    };
}

function ids(abilities: ConversationAbilities, item: InboxConversation, actorId: string | null = ACTOR) {
    return conversationMenuActions(item, abilities, actorId).map((action) => action.id);
}

describe("conversationMenuActions", () => {
    const writer = conversationAbilities("operator", true);
    const manager = conversationAbilities("manager", true);
    const viewer = conversationAbilities("operator", false);

    it("offers takeover, assign and close for an AI-owned conversation to a writer", () => {
        expect(ids(writer, conversation())).toEqual(["takeover", "assign", "close"]);
    });

    it("offers takeover and handback for a queued conversation with an assistant", () => {
        expect(
            ids(
                conversationAbilities("operator", true, "agent_1"),
                conversation({ status: "transferred", owner_type: "queue" }),
            ),
        ).toEqual(["takeover", "handback", "assign", "close"]);
    });

    it("does not offer handback for a queued conversation without an assistant", () => {
        expect(
            ids(
                conversationAbilities("operator", true, "agent_1"),
                conversation({ status: "transferred", owner_type: "queue", agent_id: null }),
            ),
        ).not.toContain("handback");
        expect(
            ids(
                conversationAbilities("operator", true, null),
                conversation({ status: "transferred", owner_type: "queue" }),
            ),
        ).not.toContain("handback");
        expect(
            ids(
                viewer,
                conversation({ status: "transferred", owner_type: "queue" }),
            ),
        ).not.toContain("handback");
    });

    it("offers handback, assign, unassign and close when the conversation is mine", () => {
        expect(
            ids(writer, conversation({ assignee_id: ACTOR, assignee: { id: ACTOR, name: "Marina" } })),
        ).toEqual(["handback", "assign", "unassign", "close"]);
    });

    it("offers handback but not unassign for another attendant's conversation", () => {
        expect(
            ids(
                writer,
                conversation({
                    assignee_id: "actor_2",
                    assignee: { id: "actor_2", name: "Leo" },
                }),
            ),
        ).toEqual(["handback", "assign", "close"]);
    });

    it("offers reopen only for a closed conversation", () => {
        expect(ids(writer, conversation({ status: "closed" }))).toEqual(["reopen"]);
        const closed = conversationMenuActions(
            conversation({ status: "closed" }),
            writer,
            ACTOR,
        );
        expect(closed[0]?.danger).toBeUndefined();
    });

    it("marks close as the danger action", () => {
        const close = conversationMenuActions(conversation(), writer, ACTOR).find(
            (action) => action.id === "close",
        );
        expect(close?.danger).toBe(true);
        expect(close?.labelKey).toBe("conversation.close");
    });

    it("removes takeover, handback, assign and unassign from personal conversations", () => {
        const personalMine = conversation({
            personal: true,
            assignee_id: ACTOR,
            assignee: { id: ACTOR, name: "Marina" },
        });
        expect(ids(writer, personalMine)).toEqual(["close"]);
        expect(ids(manager, personalMine)).toEqual(["close"]);
        expect(
            ids(
                writer,
                conversation({
                    personal: true,
                    status: "transferred",
                    owner_type: "queue",
                    agent_id: "agent_1",
                }),
            ),
        ).toEqual(["close"]);
        expect(ids(writer, conversation({ personal: true, status: "closed" }))).toEqual([
            "reopen",
        ]);
        expect(ids(viewer, personalMine)).toEqual([]);
    });

    it("offers nothing to a viewer, not even reopen", () => {
        expect(ids(viewer, conversation())).toEqual([]);
        expect(ids(viewer, conversation({ status: "closed" }))).toEqual([]);
    });

    it("keeps assign for a manager who cannot assign self beyond the writer set", () => {
        expect(ids(manager, conversation({ assignee_id: ACTOR }))).toEqual([
            "handback",
            "assign",
            "unassign",
            "close",
        ]);
    });

    it("does not offer takeover once a human owns the conversation", () => {
        expect(ids(writer, conversation({ assignee_id: "actor_2" }))).not.toContain("takeover");
    });

    it("hides handback for an assistant-less conversation to every writer role", () => {
        for (const role of ["operator", "manager", "owner"] as const) {
            const abilities = conversationAbilities(role, true, null);
            const item = conversation({
                agent_id: null,
                agent_name: null,
                assignee_id: ACTOR,
                assignee: { id: ACTOR, name: "Marina" },
            });
            const actions = ids(abilities, item);
            expect(actions).not.toContain("handback");
            expect(actions).toContain("assign");
            expect(actions).toContain("close");
            expect(
                ids(conversationAbilities(role, true, "agent_1"), conversation({ assignee_id: ACTOR })),
            ).toContain("handback");
            expect(
                ids(
                    conversationAbilities(role, true),
                    conversation({ agent_id: null, assignee_id: ACTOR }),
                ),
            ).not.toContain("handback");
        }
    });
});
