import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import type { Agent } from "../../api/agents";
import { setLocale } from "../../i18n";
import type { WhatsappConnection } from "./channelData";
import { EssentialChannels } from "./EssentialChannels";

const ORG = "org_channels_cards";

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

function connection(id: string, phone: string, state = "connected"): WhatsappConnection {
    return {
        integration: {
            id,
            kind: "whatsapp",
            status: "active",
            connection_state: state,
            version: 1,
            has_secret: true,
            configuration: { phone },
        },
        agent,
        phone,
        instance: `instance_${id}`,
        state,
        connected: state === "connected",
    };
}

function mount(channels: WhatsappConnection[]) {
    return render(
        <MemoryRouter>
            <EssentialChannels
                orgId={ORG}
                whatsappChannels={channels}
                site={null}
                matrix={null}
                onManageWhatsapp={vi.fn()}
                onReconnect={vi.fn()}
                onAddNumber={vi.fn()}
                onOpenSite={vi.fn()}
                onCopySite={vi.fn()}
                onOpenElement={vi.fn()}
            />
        </MemoryRouter>,
    );
}

afterEach(() => {
    cleanup();
    act(() => setLocale("en-US"));
});

describe("EssentialChannels phone display", () => {
    it("shows the single WhatsApp number formatted", () => {
        mount([connection("int_1", "5521973900086")]);

        expect(screen.getByText("+55 (21) 97390-0086")).toBeInTheDocument();
        expect(screen.queryByText("5521973900086")).toBeNull();
        expect(screen.getByText("Number")).toBeInTheDocument();
    });

    it("shows every number formatted when there is more than one", () => {
        mount([
            connection("int_1", "5521973900086"),
            connection("int_2", "+5511999999999", "disconnected"),
        ]);

        expect(screen.getByText("+55 (21) 97390-0086")).toBeInTheDocument();
        expect(screen.getByText("+55 (11) 99999-9999")).toBeInTheDocument();
        expect(screen.queryByText("5521973900086")).toBeNull();
    });

    it("keeps a number without a country code as it is", () => {
        mount([connection("int_1", "(21) 97390-0086")]);

        expect(screen.getByText("(21) 97390-0086")).toBeInTheDocument();
    });

    it("shows the formatted number in the mobile line", () => {
        mount([connection("int_1", "5521973900086")]);

        expect(
            document.querySelector(".poph-ch-card__mobile-line")?.textContent,
        ).toBe("+55 (21) 97390-0086 · Example assistant");
    });
});
