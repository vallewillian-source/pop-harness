import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen } from "@testing-library/react";
import type { Agent } from "../../api/agents";
import { setLocale } from "../../i18n";
import { whatsapp as ptBRWhatsapp } from "../../i18n/pt-BR/whatsapp";
import { channels as ptBRChannels } from "../../i18n/pt-BR/channels";
import type { WhatsappConnection } from "./channelData";
import { DisconnectDialog } from "./DisconnectDialog";

const ORG = "org_channels_disconnect";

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

function connection(phone: string, assistant: Agent | null = agent): WhatsappConnection {
    return {
        integration: {
            id: "int_1",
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
        instance: "instance_1",
        state: "connected",
        connected: true,
    };
}

function memberConnection(phone: string, name = "Alice Souza"): WhatsappConnection {
    return {
        integration: {
            id: "int_member",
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
        instance: "instance_member",
        state: "connected",
        connected: true,
    };
}

function mount(whatsapp: WhatsappConnection | null) {
    return render(
        <DisconnectDialog
            open
            connection={whatsapp}
            busy={false}
            error=""
            onOpenChange={vi.fn()}
            onConfirm={vi.fn()}
        />,
    );
}

afterEach(() => {
    cleanup();
    act(() => setLocale("en-US"));
});

describe("DisconnectDialog title", () => {
    it("shows the number formatted", () => {
        mount(connection("5521973900086"));

        expect(screen.getByText("Disconnect WhatsApp +55 (21) 97390-0086?")).toBeInTheDocument();
        expect(screen.queryByText(/5521973900086/)).toBeNull();
    });

    it("shows the number formatted in Brazilian Portuguese", () => {
        act(() => setLocale("pt-BR"));
        mount(connection("5521973900086"));

        expect(
            screen.getByText(ptBRWhatsapp.disconnectTitle.replace("{phone}", "+55 (21) 97390-0086")),
        ).toBeInTheDocument();
    });

    it("shows the assistant-less bullet without naming an assistant", () => {
        mount(connection("5521973900086", null));

        expect(
            screen.getByText(
                "Messages to this number will stop reaching Conversations right away.",
            ),
        ).toBeInTheDocument();
        expect(screen.queryByText(/Assistant .* will stop answering/)).toBeNull();
        expect(
            screen.getByText("To answer again, you will need to scan a new QR code on the phone."),
        ).toBeInTheDocument();
    });

    it("says the other numbers keep working in both locales", () => {
        mount(connection("5521973900086"));
        expect(screen.getByText("The other numbers keep working.")).toBeInTheDocument();

        act(() => setLocale("pt-BR"));
        mount(connection("5521973900086"));
        expect(screen.getAllByText(ptBRChannels.disconnectOthersKeep).length).toBeGreaterThan(0);
    });

    it("shows the assistant-less bullet in Brazilian Portuguese", () => {
        act(() => setLocale("pt-BR"));
        mount(connection("5521973900086", null));

        expect(
            screen.getByText(ptBRWhatsapp.disconnectBulletNoAssistant),
        ).toBeInTheDocument();
    });

    it("names the member owner in the first bullet without assistant wording", () => {
        mount(memberConnection("5521973900086"));

        expect(
            screen.getByText(
                "Messages to this number will stop reaching Alice Souza's Comigo right away.",
            ),
        ).toBeInTheDocument();
        expect(screen.queryByText(/Assistant .* will stop answering/)).toBeNull();
        expect(
            screen.getByText("The other numbers keep working."),
        ).toBeInTheDocument();
        expect(
            screen.getByText("To answer again, you will need to scan a new QR code on the phone."),
        ).toBeInTheDocument();
    });

    it("shows the member bullet in Brazilian Portuguese", () => {
        act(() => setLocale("pt-BR"));
        mount(memberConnection("5521973900086"));

        expect(
            screen.getByText(
                ptBRWhatsapp.disconnectBulletMember.replace("{name}", "Alice Souza"),
            ),
        ).toBeInTheDocument();
        expect(
            screen.queryByText(
                ptBRWhatsapp.disconnectBulletOne.replace("{agent}", "Alice Souza"),
            ),
        ).toBeNull();
    });
});
