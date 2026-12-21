import type { ConversationMessage } from "@console/api/conversation";
import type { InboxConversation } from "@console/api/inbox";
import {
    attachmentsFromMessages,
    assigneeOptions,
    departmentMembers,
    formatStartedAt,
    integrationPhone,
    memberLineOwner,
    memberLineOwnerId,
    membersPath,
    ownerCard,
    ownerKind,
    peopleFromMembersPage,
    selectedAssigneeLabel,
    viaNumberFor,
    whatsappNumberMap,
    type Translate,
} from "./detailsData";

const translate: Translate = (key, params) => {
    if (params === undefined) return key;
    const entries = Object.entries(params)
        .map(([name, value]) => `${name}=${value}`)
        .join(",");
    return `${key}(${entries})`;
};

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
        target_department_id: "dep_1",
        assignee_id: null,
        version: 1,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        last_message_at: null,
        ...overrides,
    };
}

describe("ownerKind", () => {
    it("classifies closed, queue, ai and human owners", () => {
        expect(ownerKind(conversation({ status: "closed" }), "user:a")).toBe("closed");
        expect(ownerKind(conversation({ owner_type: "closed" }), "user:a")).toBe("closed");
        expect(ownerKind(conversation({ owner_type: "queue" }), "user:a")).toBe("queue");
        expect(ownerKind(conversation({ owner_type: "agent" }), "user:a")).toBe("ai");
        expect(ownerKind(conversation({ owner_type: "ai" }), "user:a")).toBe("ai");
        expect(ownerKind(conversation({ owner_type: "human" }), "user:a")).toBe("human-other");
        expect(ownerKind(conversation({ status: "transferred" }), "user:a")).toBe("queue");
        expect(ownerKind(conversation({ owner_type: null }), "user:a")).toBe("ai");
    });

    it("tells the current actor apart from another assignee", () => {
        expect(ownerKind(conversation({ assignee_id: "user:actor_1" }), "actor_1")).toBe(
            "human-you",
        );
        expect(ownerKind(conversation({ assignee_id: "actor_1" }), "user:actor_1")).toBe(
            "human-you",
        );
        expect(ownerKind(conversation({ assignee_id: "user:other" }), "actor_1")).toBe(
            "human-other",
        );
        expect(ownerKind(conversation({ assignee: { id: "user:other", name: "Other" } }), "actor_1")).toBe(
            "human-other",
        );
        expect(ownerKind(conversation({ assignee_id: "user:other" }), null)).toBe("human-other");
    });
});

describe("member line owner", () => {
    it("recognizes a member line only without an assistant and with an owner id", () => {
        const line = conversation({
            agent_id: null,
            channel_owner_actor_id: "user:alice",
        });
        expect(memberLineOwnerId(line)).toBe("user:alice");
        expect(
            memberLineOwnerId(conversation({ agent_id: null, channel_owner_actor_id: "  " })),
        ).toBeNull();
        expect(
            memberLineOwnerId(conversation({ agent_id: null, channel_owner_actor_id: null })),
        ).toBeNull();
        expect(memberLineOwnerId(conversation())).toBeNull();
        expect(
            memberLineOwnerId(
                conversation({ agent_id: "agent_1", channel_owner_actor_id: "user:alice" }),
            ),
        ).toBeNull();
    });

    it("resolves the name from people and falls back to the actor id", () => {
        const line = conversation({
            agent_id: null,
            channel_owner_actor_id: "user:alice",
        });
        expect(memberLineOwner(line, [{ actorId: "user:alice", name: "  Alice Prado  " }])).toEqual(
            { actorId: "user:alice", name: "Alice Prado" },
        );
        expect(memberLineOwner(line, [{ actorId: "alice", name: "Alice Prado" }])).toEqual({
            actorId: "user:alice",
            name: "Alice Prado",
        });
        expect(memberLineOwner(line, [])).toEqual({ actorId: "user:alice", name: "alice" });
        expect(memberLineOwner(line, [{ actorId: "user:alice", name: "   " }])).toEqual({
            actorId: "user:alice",
            name: "alice",
        });
        expect(memberLineOwner(conversation(), [])).toBeNull();
    });
});

describe("ownerCard", () => {
    const base = {
        actorId: "user:actor_1",
        actorName: "Marina Souza",
        memberOwner: null,
        departmentName: "Reception",
        translate,
    };

    it("shows the member line owner and its WhatsApp notice", () => {
        const info = ownerCard({
            ...base,
            conversation: conversation({
                agent_id: null,
                agent_name: null,
                channel_owner_actor_id: "user:alice",
                status: "transferred",
                owner_type: "human",
                assignee_id: "user:alice",
            }),
            memberOwner: { actorId: "user:alice", name: "Alice Prado" },
        });
        expect(info.title).toBe("Alice Prado");
        expect(info.status).toBe("inbox.memberWhatsapp(name=Alice Prado)");
        expect(info.avatar).toEqual({ identity: "members", name: "Alice Prado" });
        expect(info.tone).toBeNull();
    });

    it("shows the AI owner with the agent avatar", () => {
        const info = ownerCard({ ...base, conversation: conversation() });
        expect(info).toMatchObject({
            kind: "ai",
            title: "Bia",
            status: "conversation.ownerAiStatus",
            tone: null,
            avatar: {
                identity: "agents",
                name: "Bia",
                agentId: "agent_1",
                avatarVersion: null,
                borderColor: null,
            },
        });
    });

    it("falls back to the generic AI name when the agent name is blank", () => {
        const info = ownerCard({
            ...base,
            conversation: conversation({ agent_name: "  " }),
        });
        expect(info.title).toBe("conversation.ownerAiName");
    });

    it("shows no assistant with the queue tone for an assistant-less AI conversation", () => {
        const info = ownerCard({
            ...base,
            conversation: conversation({ agent_id: null, agent_name: "Bia" }),
        });
        expect(info).toMatchObject({
            kind: "ai",
            title: "inbox.noAssistant",
            status: "conversation.ownerQueueStatus(department=Reception)",
            avatar: null,
            tone: "queue",
        });
    });

    it("shows the queue owner with and without a department", () => {
        const queued = ownerCard({
            ...base,
            conversation: conversation({
                status: "transferred",
                owner_type: "queue",
                agent_id: null,
            }),
        });
        expect(queued).toMatchObject({
            kind: "queue",
            title: "inbox.noAssistant",
            status: "conversation.ownerQueueStatus(department=Reception)",
            avatar: null,
            tone: "queue",
        });
        const withoutDepartment = ownerCard({
            ...base,
            departmentName: "",
            conversation: conversation({ owner_type: "queue" }),
        });
        expect(withoutDepartment.title).toBe("conversation.ownerQueue");
        expect(withoutDepartment.status).toBe("conversation.ownerQueueStatusAny");
    });

    it("shows you as the owner for the current actor", () => {
        const info = ownerCard({
            ...base,
            conversation: conversation({
                status: "transferred",
                assignee_id: "user:actor_1",
            }),
        });
        expect(info).toMatchObject({
            kind: "human-you",
            title: "conversation.ownerYou",
            status: "conversation.ownerHumanStatus",
            avatar: { identity: "members", name: "Marina Souza" },
            tone: null,
        });
        const nameless = ownerCard({
            ...base,
            actorName: "  ",
            conversation: conversation({ status: "transferred", assignee_id: "actor_1" }),
        });
        expect(nameless.avatar).toEqual({
            identity: "members",
            name: "conversation.ownerYou",
        });
    });

    it("shows the human status without an assistant", () => {
        const info = ownerCard({
            ...base,
            conversation: conversation({
                agent_id: null,
                status: "transferred",
                assignee_id: "user:actor_1",
            }),
        });
        expect(info.status).toBe("inbox.noAssistant");
    });

    it("shows another assignee without the user prefix", () => {
        const info = ownerCard({
            ...base,
            conversation: conversation({
                status: "transferred",
                assignee_id: "user:usr_2",
            }),
        });
        expect(info).toMatchObject({
            kind: "human-other",
            title: "usr_2",
            status: "conversation.ownerHumanStatus",
            avatar: { identity: "members", name: "usr_2" },
        });
        const unassigned = ownerCard({
            ...base,
            conversation: conversation({ status: "transferred", owner_type: "human" }),
        });
        expect(unassigned.title).toBe("inbox.ownerHumanLineFallback");
    });

    it("shows the closed owner with the closed tone", () => {
        const closed = ownerCard({
            ...base,
            conversation: conversation({ status: "closed" }),
        });
        expect(closed).toMatchObject({
            kind: "closed",
            title: "conversation.ownerClosed",
            status: "conversation.ownerClosedStatus",
            avatar: null,
            tone: "closed",
        });
        const closedWithoutAssistant = ownerCard({
            ...base,
            conversation: conversation({ status: "closed", agent_id: null }),
        });
        expect(closedWithoutAssistant.title).toBe("inbox.noAssistant");
    });
});

describe("assigneeOptions", () => {
    it("offers you first, keeps an outside assignee and lists department members", () => {
        const options = assigneeOptions({
            actorId: "user:actor_1",
            assignee: "",
            memberOwner: null,
            members: ["user:actor_1", "user:usr_2", "user:usr_3"],
            translate,
        });
        expect(options).toEqual([
            { value: "user:actor_1", label: "conversation.assignSelf" },
            { value: "user:usr_2", label: "usr_2" },
            { value: "user:usr_3", label: "usr_3" },
        ]);
    });

    it("keeps the current self assignee as the first option", () => {
        const options = assigneeOptions({
            actorId: "actor_1",
            assignee: "user:actor_1",
            memberOwner: null,
            members: ["actor_1", "user:usr_2"],
            translate,
        });
        expect(options[0]).toEqual({ value: "user:actor_1", label: "conversation.assignSelf" });
        expect(options).toHaveLength(2);
    });

    it("includes an assignee outside the members and names the member line owner", () => {
        const options = assigneeOptions({
            actorId: null,
            assignee: "user:alice",
            memberOwner: { actorId: "user:alice", name: "Alice Prado" },
            members: ["user:alice", "user:bob"],
            translate,
        });
        expect(options).toEqual([
            { value: "user:alice", label: "Alice Prado" },
            { value: "user:bob", label: "bob" },
        ]);
    });

    it("resolves the selected label", () => {
        const options = [
            { value: "user:actor_1", label: "You" },
            { value: "user:usr_2", label: "usr_2" },
        ];
        expect(
            selectedAssigneeLabel({
                assignee: "",
                options,
                memberOwner: null,
                translate,
            }),
        ).toBe("conversation.assignNone");
        expect(
            selectedAssigneeLabel({
                assignee: "actor_1",
                options,
                memberOwner: null,
                translate,
            }),
        ).toBe("You");
        expect(
            selectedAssigneeLabel({
                assignee: "user:alice",
                options,
                memberOwner: { actorId: "user:alice", name: "Alice Prado" },
                translate,
            }),
        ).toBe("Alice Prado");
        expect(
            selectedAssigneeLabel({
                assignee: "user:ghost",
                options,
                memberOwner: null,
                translate,
            }),
        ).toBe("ghost");
    });
});

describe("members and people", () => {
    it("builds the members path", () => {
        expect(membersPath("org_1")).toBe("/admin/v1/orgs/org_1/members");
    });

    it("collects department members sorted and unique", () => {
        const page = {
            items: [
                { department_id: "dep_1", actor_ids: ["user:b", "user:a", "user:a"] },
                { department_id: "dep_2", actor_ids: ["user:c"] },
            ],
            next_cursor: null,
        };
        expect(departmentMembers(page, "dep_1")).toEqual(["user:a", "user:b"]);
        expect(departmentMembers(page, "dep_2")).toEqual(["user:c"]);
        expect(departmentMembers(page, null)).toEqual(["user:a", "user:b", "user:c"]);
    });

    it("reads display names from the members page and falls back to the actor id", () => {
        const people = peopleFromMembersPage({
            items: [
                {
                    department_id: "dep_1",
                    actor_ids: ["user:zed", "user:alice"],
                    actors: [
                        { actor_id: "user:alice", display_name: "Alice Prado" },
                        { actor_id: "user:zed", display_name: "  " },
                    ],
                },
            ],
            next_cursor: null,
        });
        expect(people).toEqual([
            { actorId: "user:alice", name: "Alice Prado" },
            { actorId: "user:zed", name: "zed" },
        ]);
    });
});

describe("whatsapp numbers", () => {
    const integrations = [
        { id: "int_1", kind: "whatsapp", configuration: { phone: "5511999990000" } },
        { id: "int_2", kind: "whatsapp", configuration: { number: "5521988880000" } },
        { id: "int_3", kind: "site", configuration: { phone: "5511977770000" } },
        { id: "int_4", kind: "whatsapp", configuration: { phone: "  " } },
    ];

    it("reads the phone from the configuration keys", () => {
        expect(integrationPhone(integrations[0]!)).toBe("5511999990000");
        expect(integrationPhone(integrations[1]!)).toBe("5521988880000");
        expect(integrationPhone(integrations[3]!)).toBe("");
    });

    it("maps only whatsapp integrations with a phone", () => {
        const numbers = whatsappNumberMap(integrations);
        expect(Array.from(numbers.entries())).toEqual([
            ["int_1", "+55 (11) 99999-0000"],
            ["int_2", "+55 (21) 98888-0000"],
        ]);
    });

    it("shows the via number only when there are multiple numbers", () => {
        const numbers = whatsappNumberMap(integrations);
        expect(viaNumberFor(conversation({ integration_id: "int_1" }), numbers)).toBe(
            "+55 (11) 99999-0000",
        );
        expect(viaNumberFor(conversation({ integration_id: "int_3" }), numbers)).toBeUndefined();
        expect(
            viaNumberFor(
                conversation({ integration_id: "int_1" }),
                whatsappNumberMap([integrations[0]!]),
            ),
        ).toBeUndefined();
        expect(viaNumberFor(conversation(), numbers)).toBeUndefined();
    });
});

describe("attachments and dates", () => {
    function message(id: string, attachments: ConversationMessage["attachments"]): ConversationMessage {
        return {
            id,
            org_id: "org_1",
            conversation_id: "conv_1",
            direction: "in",
            role: "user",
            origin: "human",
            author_id: null,
            author_name: null,
            text: null,
            attachments,
            turn_id: null,
            created_at: 1,
        };
    }

    it("collects unique attachments across messages", () => {
        const list = attachmentsFromMessages([
            message("m1", [
                {
                    id: "att_1",
                    name: "exam.pdf",
                    mime: "application/pdf",
                    size_bytes: 2048,
                    url: null,
                },
            ]),
            message("m2", [
                {
                    id: "att_1",
                    name: "exam.pdf",
                    mime: "application/pdf",
                    size_bytes: 2048,
                    url: null,
                },
                { id: "att_2", name: "photo.png", mime: "image/png", size_bytes: 1024, url: null },
            ]),
            message("m3", null),
        ]);
        expect(list.map((item) => item.id)).toEqual(["att_1", "att_2"]);
        expect(list[0]).toEqual({
            id: "att_1",
            name: "exam.pdf",
            mime: "application/pdf",
            sizeBytes: 2048,
            url: null,
        });
    });

    it("formats the started date and time for the locale", () => {
        const timestamp = Date.UTC(2026, 0, 15, 13, 45);
        const formatted = formatStartedAt("en-US", timestamp);
        expect(formatted).toContain(" · ");
        const [date, time] = formatted.split(" · ");
        expect(date).toMatch(/^01\/15\/2026$/);
        expect(time).toMatch(/^\d{1,2}:\d{2}\s?(AM|PM)$/);
    });
});
