import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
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

function connection(id: string, phone: string): WhatsappConnection {
    return {
        integration: {
            id,
            kind: "whatsapp",
            status: "active",
            connection_state: "connected",
            version: 1,
            has_secret: true,
            configuration: { phone },
        },
        agent,
        phone,
        instance: `instance_${id}`,
        state: "connected",
        connected: true,
    };
}

function mount(channels: WhatsappConnection[]) {
    new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/manifests/whatsapp`, {
            status: 404,
            body: { code: "not_found", message: "no manifest" },
        })
        .install();
    return render(
        <AdvancedChannels
            orgId={ORG}
            rows={channels.map((item) => ({ integration: item.integration, agent }))}
            whatsappChannels={channels}
            sites={[]}
            matrix={null}
            spacesCount={0}
            onInspect={vi.fn()}
            onManageWhatsapp={vi.fn()}
            onSchema={vi.fn()}
            onOpenElementAdvanced={vi.fn()}
            onOpenElement={vi.fn()}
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
});
