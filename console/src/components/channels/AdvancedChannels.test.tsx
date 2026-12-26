import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { Agent } from "../../api/agents";
import { FakeServer } from "../../testing/server";
import type { WhatsappConnection } from "./channelData";
import { AdvancedChannels } from "./AdvancedChannels";

const ORG = "org_channels_advanced";

const agent: Agent = {
    id: "agent_1",
    org_id: ORG,
    name: "Example assistant",
    slug: "example-assistant",
    description: "",
    status: "active",
    default_department_id: null,
    human_handoff_department_id: null,
    version: 1,
    created_at: 1,
    updated_at: 1,
};

function connection(
    id: string,
    phone: string,
    assistant: Agent | null = agent,
): WhatsappConnection {
    return {
        integration: {
            id,
            agent_id: assistant === null ? null : assistant.id,
            kind: "whatsapp",
            status: "active",
            connection_state: "connected",
            version: 1,
            has_secret: true,
            configuration: { phone },
        },
        agent: assistant,
        department: null,
        owner:
            assistant === null
                ? { kind: "none", department: null }
                : { kind: "agent", agent: assistant },
        phone,
        instance: `instance_${id}`,
        state: "connected",
        connected: true,
    };
}

function memberConnection(
    id: string,
    phone: string,
    name = "Alice Souza",
): WhatsappConnection {
    return {
        integration: {
            id,
            agent_id: null,
            owner_kind: "member",
            owner_actor_id: "user:alice",
            kind: "whatsapp",
            status: "active",
            connection_state: "connected",
            version: 1,
            has_secret: true,
            configuration: { phone },
        },
        agent: null,
        department: null,
        owner: { kind: "member", person: { actorId: "user:alice", name } },
        phone,
        instance: `instance_${id}`,
        state: "connected",
        connected: true,
    };
}

function mount(
    channels: WhatsappConnection[],
    onManageWhatsapp: (connection: WhatsappConnection) => void = vi.fn(),
    options: {
        contactSourceIds?: readonly string[];
        onOpenContacts?: (integrationId: string) => void;
    } = {},
) {
    new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/manifests/whatsapp`, {
            status: 404,
            body: { code: "not_found", message: "no manifest" },
        })
        .install();
    return render(
        <AdvancedChannels
            orgId={ORG}
            rows={channels}
            whatsappChannels={channels}
            sites={[]}
            matrix={null}
            spacesCount={0}
            onInspect={vi.fn()}
            onManageWhatsapp={onManageWhatsapp}
            onSchema={vi.fn()}
            onOpenElementAdvanced={vi.fn()}
            onOpenElement={vi.fn()}
            contactSourceIds={options.contactSourceIds}
            onOpenContacts={options.onOpenContacts}
        />,
    );
}

afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
});

describe("AdvancedChannels WhatsApp card", () => {
    it("shows the number formatted in the card title", () => {
        mount([connection("int_1", "5521973900086")]);

        expect(screen.getByText("WhatsApp · +55 (21) 97390-0086")).toBeInTheDocument();
        expect(screen.queryByText(/5521973900086/)).toBeNull();
    });

    it("keeps the technical identifiers untouched next to the formatted number", () => {
        mount([connection("int_1", "5521973900086")]);

        expect(screen.getAllByText("int_1").length).toBeGreaterThan(0);
        expect(screen.getAllByText("whatsapp").length).toBeGreaterThan(0);
    });

    it("shows the no-owner label in the owner column and card", () => {
        mount([connection("int_less", "5521973900086", null)]);

        expect(screen.getByText("OWNER")).toBeInTheDocument();
        expect(screen.getAllByText("No owner").length).toBe(1);
        expect(screen.getByText("No owner · connected")).toBeInTheDocument();
        expect(screen.queryByText("Example assistant")).toBeNull();
    });

    it("shows the member name in the owner column and card without No owner", () => {
        mount([memberConnection("int_member", "5521973900086")]);

        expect(screen.getByText("Alice Souza")).toBeInTheDocument();
        expect(screen.getByText("Alice Souza · connected")).toBeInTheDocument();
        expect(screen.queryByText("No owner")).toBeNull();
        expect(screen.queryByText("No assistant")).toBeNull();
    });
});

describe("AdvancedChannels multiple numbers", () => {
    it("shows one technical line per number and inspects that number", () => {
        const onManage = vi.fn();
        const first = connection("int_a", "5521973900086");
        const second = connection("int_b", "+5511999999999", null);
        mount([first, second], onManage);

        expect(screen.getByText("+55 (21) 97390-0086")).toBeInTheDocument();
        expect(screen.getByText("+55 (11) 99999-9999")).toBeInTheDocument();
        expect(screen.getByText("Example assistant · connected")).toBeInTheDocument();
        expect(screen.getByText("No owner · connected")).toBeInTheDocument();
        const card = document.querySelector(".poph-ch-adv__cards .poph-ch-adv__card");
        if (!(card instanceof HTMLElement)) throw new Error("missing WhatsApp card");
        const buttons = within(card).getAllByRole("button", { name: "Inspect" });
        expect(buttons).toHaveLength(2);
        fireEvent.click(buttons[1]!);
        expect(onManage).toHaveBeenCalledWith(second);
    });
});

describe("AdvancedChannels contacts action", () => {
    it("shows Contacts only in the menu of the row whose channel has contacts", async () => {
        const onOpenContacts = vi.fn();
        const first = connection("int_a", "5521973900086");
        const second = connection("int_b", "+5511999999999");
        mount([first, second], vi.fn(), {
            contactSourceIds: ["int_a"],
            onOpenContacts,
        });
        await act(async () => undefined);
        const ids = Array.from(document.querySelectorAll(".poph-ch-tech__id"));
        const rowA = ids.find((cell) => cell.textContent === "int_a")?.closest("tr");
        const rowB = ids.find((cell) => cell.textContent === "int_b")?.closest("tr");
        if (rowA === null || rowA === undefined || rowB === null || rowB === undefined) {
            throw new Error("missing table rows");
        }
        fireEvent.click(within(rowA).getByRole("button", { name: /actions/i }));
        fireEvent.click(await screen.findByRole("menuitem", { name: "Contacts" }));
        expect(onOpenContacts).toHaveBeenCalledWith("int_a");

        fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
        await act(async () => undefined);
        fireEvent.click(within(rowB).getByRole("button", { name: /actions/i }));
        expect(screen.queryByRole("menuitem", { name: "Contacts" })).toBeNull();
    });

    it("shows Contacts on the WhatsApp card only for channels with contacts", () => {
        const onOpenContacts = vi.fn();
        const first = connection("int_a", "5521973900086");
        const second = connection("int_b", "+5511999999999");
        mount([first, second], vi.fn(), {
            contactSourceIds: ["int_b"],
            onOpenContacts,
        });
        const card = document.querySelector(".poph-ch-adv__cards .poph-ch-adv__card");
        if (!(card instanceof HTMLElement)) throw new Error("missing WhatsApp card");
        const buttons = within(card).getAllByRole("button", { name: "Contacts" });
        expect(buttons).toHaveLength(1);
        fireEvent.click(buttons[0] as HTMLElement);
        expect(onOpenContacts).toHaveBeenCalledWith("int_b");
    });
});
