import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen } from "@testing-library/react";
import type { Agent } from "../../api/agents";
import { setLocale } from "../../i18n";
import { whatsapp as ptBRWhatsapp } from "../../i18n/pt-BR/whatsapp";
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

function connection(phone: string): WhatsappConnection {
    return {
        integration: {
            id: "int_1",
            kind: "whatsapp",
            status: "active",
            connection_state: "connected",
            version: 1,
            has_secret: true,
            configuration: { phone },
        },
        agent,
        phone,
        instance: "instance_1",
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
});
