import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { InboxRightPanel } from "./InboxRightPanel";
import type { InboxConversation } from "../../api/inbox";
import type { ConversationAbilities } from "./conversationData";
import { clearPeopleCache } from "../../hooks/usePeople";
import { FakeServer } from "../../testing/server";
import { setLocale } from "../../i18n";

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: {
            token: "poph_test",
            scope: "org",
            orgs: [],
            kind: "human",
            role: "manager",
            level: "write",
            user: {
                id: "actor_1",
                email: "marina@example.com",
                display_name: "Marina Souza",
                organizations: [],
            },
        },
        canWrite: true,
        canAdmin: true,
        level: "write",
    }),
}));

const ORG = "org_1";
const CONVERSATION = "conv_1";

const DEPARTMENTS = [
    {
        id: "dep_1",
        org_id: ORG,
        name: "Reception",
        description: "",
        status: "active",
        created_at: 1,
        updated_at: 1,
        version: 1,
    },
];

const ABILITIES: ConversationAbilities = {
    canReply: true,
    canTakeover: true,
    canHandback: true,
    canAssignSelf: true,
    canAssignOthers: true,
    canClose: true,
    canReopen: true,
    canMarkRead: true,
};

function conversation(): InboxConversation {
    return {
        id: CONVERSATION,
        org_id: ORG,
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        client_name: "Ana Paula",
        agent_name: "Bia",
        summary: null,
        target_department_id: "dep_1",
        assignee_id: null,
        version: 3,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_300_000,
        last_message_at: 1_700_000_300_000,
    };
}

function installMembers() {
    let members = ["user_2"];
    const server = new FakeServer()
        .respond("GET", "/members", () => ({
            status: 200,
            body: {
                items: [
                    {
                        department_id: "dep_1",
                        actor_ids: ["actor_1", ...members],
                        actors: members.map((actorId) => ({
                            actor_id: actorId,
                            display_name: actorId,
                        })),
                    },
                ],
                next_cursor: null,
            },
        }))
        .respond("GET", "/assistant/threads?limit=50", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .install();
    return {
        server,
        setMembers(next: string[]) {
            members = next;
        },
    };
}

function renderPanel() {
    return render(
        <InboxRightPanel
            orgId={ORG}
            conversation={conversation()}
            channelLabel="WhatsApp"
            departments={DEPARTMENTS}
            owner="ai"
            abilities={ABILITIES}
            actorId="actor_1"
            attachments={[]}
            busy={false}
            lastEventId={42}
            lastOutboxState={null}
            onClose={vi.fn()}
            onReopen={vi.fn()}
            onAssign={vi.fn()}
            onTransferDepartment={vi.fn()}
        />,
    );
}

beforeEach(() => {
    setLocale("en-US");
    window.localStorage.clear();
    clearPeopleCache();
    vi.stubGlobal("scrollTo", vi.fn());
});

afterEach(() => {
    clearPeopleCache();
    vi.unstubAllGlobals();
});

describe("inbox right panel member options refresh", () => {
    it("refetches member options when the assignee select opens", async () => {
        const { server, setMembers } = installMembers();
        renderPanel();
        await screen.findByRole("option", { name: "user_2" });
        expect(server.callsFor("GET", "/members")).toHaveLength(1);

        setMembers(["user_2", "user_3"]);
        fireEvent.focus(screen.getByLabelText("Responsible"));

        await waitFor(() => expect(server.callsFor("GET", "/members")).toHaveLength(2));
        expect(await screen.findByRole("option", { name: "user_3" })).toBeInTheDocument();
    });

    it("refetches member options when the department select opens", async () => {
        const { server, setMembers } = installMembers();
        renderPanel();
        await screen.findByRole("option", { name: "user_2" });
        expect(server.callsFor("GET", "/members")).toHaveLength(1);

        setMembers(["user_2", "user_4"]);
        fireEvent.focus(screen.getByLabelText("Department"));

        await waitFor(() => expect(server.callsFor("GET", "/members")).toHaveLength(2));
        expect(await screen.findByRole("option", { name: "user_4" })).toBeInTheDocument();
    });
});
