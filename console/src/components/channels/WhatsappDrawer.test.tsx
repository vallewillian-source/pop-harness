import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { Agent } from "../../api/agents";
import type { Department } from "../../api/structure";
import { setLocale } from "../../i18n";
import { whatsapp as ptBRWhatsapp } from "../../i18n/pt-BR/whatsapp";
import { FakeServer } from "../../testing/server";
import type { WhatsappConnection } from "./channelData";
import { WhatsappDrawer } from "./WhatsappDrawer";

const ORG = "org_channels_drawer";
const DEPARTMENT: Department = {
    id: "dept_reception",
    org_id: ORG,
    name: "Reception",
    description: "",
    status: "active",
    version: 1,
    created_at: 1,
    updated_at: 1,
};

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
            agent_id: agent.id,
            kind: "whatsapp",
            status: "active",
            connection_state: "connected",
            version: 1,
            has_secret: true,
            configuration: { phone },
        },
        agent,
        department: null,
        phone,
        instance: "instance_1",
        state: "connected",
        connected: true,
    };
}

function assistantLessConnection(phone: string): WhatsappConnection {
    return {
        integration: {
            id: "int_less",
            agent_id: null,
            kind: "whatsapp",
            status: "active",
            connection_state: "connected",
            version: 3,
            has_secret: true,
            configuration: { phone, department_id: DEPARTMENT.id },
        },
        agent: null,
        department: DEPARTMENT,
        phone,
        instance: "instance_less",
        state: "connected",
        connected: true,
    };
}

function mount(
    whatsapp: WhatsappConnection | null,
    callbacks: {
        onChangeDevice?: (connection: WhatsappConnection) => void;
        onDisconnect?: (connection: WhatsappConnection) => void;
    } = {},
) {
    return render(
        <WhatsappDrawer
            open
            orgId={ORG}
            connection={whatsapp}
            advanced={false}
            onOpenChange={vi.fn()}
            onSaved={vi.fn()}
            onDisconnect={callbacks.onDisconnect ?? vi.fn()}
            onChangeDevice={callbacks.onChangeDevice ?? vi.fn()}
            onOpenSchema={vi.fn()}
        />,
    );
}

afterEach(() => {
    cleanup();
    act(() => setLocale("en-US"));
});

describe("WhatsappDrawer title", () => {
    it("shows the number formatted", () => {
        mount(connection("5521973900086"));

        expect(screen.getByText("Manage WhatsApp · +55 (21) 97390-0086")).toBeInTheDocument();
        expect(screen.queryByText(/5521973900086/)).toBeNull();
    });

    it("shows the number formatted in Brazilian Portuguese", () => {
        act(() => setLocale("pt-BR"));
        mount(connection("+5511999999999"));

        expect(
            screen.getByText(ptBRWhatsapp.manageTitle.replace("{phone}", "+55 (11) 99999-9999")),
        ).toBeInTheDocument();
    });

    it("keeps a number without a country code as it is", () => {
        mount(connection("(21) 97390-0086"));

        expect(screen.getByText("Manage WhatsApp · (21) 97390-0086")).toBeInTheDocument();
    });
});

describe("WhatsappDrawer assistant-less channel", () => {
    afterEach(() => {
        vi.unstubAllGlobals();
    });

    it("shows No assistant disabled, the department hint and hides auto answer", () => {
        mount(assistantLessConnection("5521973900086"));

        expect(screen.getByText("No assistant")).toBeInTheDocument();
        expect(screen.getByRole("combobox", { name: "Linked assistant" })).toBeDisabled();
        expect(
            screen.getByText(
                "Messages to this number go to the Reception department queue in Conversations. Nobody replies automatically.",
            ),
        ).toBeInTheDocument();
        expect(screen.queryByText("Answer messages automatically")).toBeNull();
        expect(screen.queryByRole("switch")).toBeNull();
        expect(screen.getByRole("button", { name: "Change device (QR)" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Disconnect WhatsApp" })).toBeInTheDocument();
    });

    it("renders the assistant-less strings in Brazilian Portuguese", () => {
        act(() => setLocale("pt-BR"));
        mount(assistantLessConnection("5521973900086"));

        expect(screen.getByText(ptBRWhatsapp.noAssistantLinked)).toBeInTheDocument();
        expect(
            screen.getByText(
                ptBRWhatsapp.noAssistantLinkedHint.replace("{department}", "Reception"),
            ),
        ).toBeInTheDocument();
        expect(screen.queryByText(ptBRWhatsapp.autoAnswer)).toBeNull();
    });

    it("checks the connection through the organization route", async () => {
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/integrations/int_less/whatsapp/state`, {
                status: 200,
                body: { state: "open", connection_state: "connected", phone: "5521973900086" },
            })
            .install();
        mount(assistantLessConnection("5521973900086"));

        fireEvent.click(screen.getByRole("button", { name: "Check now" }));

        await waitFor(() => {
            expect(
                server.callsFor(
                    "GET",
                    `/admin/v1/orgs/${ORG}/integrations/int_less/whatsapp/state`,
                ),
            ).toHaveLength(1);
        });
        expect(server.callsFor("GET", "/agents/")).toHaveLength(0);
        expect(await screen.findAllByText("Connected · Answering normally")).not.toHaveLength(0);
    });

    it("passes change device and disconnect without touching an assistant", () => {
        const onChangeDevice = vi.fn();
        const onDisconnect = vi.fn();
        const channel = assistantLessConnection("5521973900086");
        mount(channel, { onChangeDevice, onDisconnect });

        fireEvent.click(screen.getByRole("button", { name: "Change device (QR)" }));
        fireEvent.click(screen.getByRole("button", { name: "Disconnect WhatsApp" }));

        expect(onChangeDevice).toHaveBeenCalledWith(channel);
        expect(onDisconnect).toHaveBeenCalledWith(channel);
    });
});
