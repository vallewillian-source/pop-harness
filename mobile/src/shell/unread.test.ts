import type { InboxConversation } from "@console/api/inbox";
import {
    inboxOwnerKind,
    inboxUnreadCount,
    isUnread,
    sameActor,
    unreadConversationMap,
} from "./unread";

function conversation(overrides: Partial<InboxConversation> & { id: string }): InboxConversation {
    return {
        org_id: "org_1",
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        summary: null,
        target_department_id: "dep_1",
        assignee_id: null,
        version: 1,
        created_at: 1,
        updated_at: 1,
        last_message_at: 1,
        unread: 0,
        ...overrides,
    };
}

describe("sameActor", () => {
    it("compares actor ids with and without the user prefix", () => {
        expect(sameActor("user:usr_ana", "usr_ana")).toBe(true);
        expect(sameActor("usr_ana", "user:usr_ana")).toBe(true);
        expect(sameActor("user:usr_ana", "user:usr_bia")).toBe(false);
    });
});

describe("inboxOwnerKind", () => {
    it("classifies closed conversations first", () => {
        expect(inboxOwnerKind(conversation({ id: "c1", status: "closed" }), "usr_ana")).toBe(
            "closed",
        );
        expect(
            inboxOwnerKind(
                conversation({ id: "c1", status: "open", owner_type: "closed" }),
                "usr_ana",
            ),
        ).toBe("closed");
    });

    it("classifies queue ownership before assignees", () => {
        expect(
            inboxOwnerKind(
                conversation({ id: "c1", status: "open", owner_type: "queue" }),
                "usr_ana",
            ),
        ).toBe("queue");
        expect(
            inboxOwnerKind(
                conversation({
                    id: "c1",
                    status: "transferred",
                    assignee_id: null,
                    target_department_id: "dep_1",
                }),
                "usr_ana",
            ),
        ).toBe("queue");
    });

    it("classifies assistant ownership", () => {
        expect(
            inboxOwnerKind(conversation({ id: "c1", owner_type: "agent" }), "usr_ana"),
        ).toBe("ai");
        expect(inboxOwnerKind(conversation({ id: "c1", assignee_id: null }), "usr_ana")).toBe(
            "ai",
        );
    });

    it("classifies assignees as mine or someone else", () => {
        expect(
            inboxOwnerKind(
                conversation({ id: "c1", assignee_id: "user:usr_ana" }),
                "usr_ana",
            ),
        ).toBe("human-you");
        expect(
            inboxOwnerKind(
                conversation({ id: "c1", assignee_id: "user:usr_bia" }),
                "usr_ana",
            ),
        ).toBe("human-other");
        expect(
            inboxOwnerKind(
                conversation({ id: "c1", assignee_id: "usr_ana", owner_type: "human" }),
                "usr_ana",
            ),
        ).toBe("human-you");
        expect(
            inboxOwnerKind(
                conversation({ id: "c1", assignee_id: null, owner_type: "human" }),
                "usr_ana",
            ),
        ).toBe("human-other");
    });
});

describe("inboxUnreadCount", () => {
    it("counts unread conversations that are mine or waiting in the queue", () => {
        const items = [
            conversation({ id: "mine", unread: 3, assignee_id: "user:usr_ana" }),
            conversation({
                id: "queue",
                unread: 1,
                status: "transferred",
                assignee_id: null,
            }),
            conversation({ id: "ai", unread: 2, assignee_id: null }),
            conversation({
                id: "other",
                unread: 4,
                assignee_id: "user:usr_bia",
            }),
            conversation({ id: "closed", unread: 5, status: "closed" }),
            conversation({ id: "read", unread: 0, assignee_id: "user:usr_ana" }),
        ];
        expect(inboxUnreadCount(items, "usr_ana")).toBe(2);
    });

    it("returns zero without an actor when nothing is queued", () => {
        expect(
            inboxUnreadCount(
                [conversation({ id: "mine", unread: 1, assignee_id: "user:usr_ana" })],
                null,
            ),
        ).toBe(0);
    });

    it("is not affected by outbound-only read markers", () => {
        expect(isUnread(conversation({ id: "c1", unread: 0 }))).toBe(false);
        expect(isUnread(conversation({ id: "c1", unread: undefined }))).toBe(false);
        expect(isUnread(conversation({ id: "c1", unread: 1 }))).toBe(true);
    });
});

describe("unreadConversationMap", () => {
    it("maps each unread conversation to its message count", () => {
        expect(
            unreadConversationMap([
                conversation({ id: "c1", unread: 2 }),
                conversation({ id: "c2", unread: 0 }),
                conversation({ id: "c3", unread: 1 }),
            ]),
        ).toEqual({ c1: 2, c3: 1 });
    });
});
