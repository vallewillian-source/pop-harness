import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import type { Agent } from "../../api/agents";
import type { Department } from "../../api/structure";
import { setLocale } from "../../i18n";
import { channels as ptBRChannels } from "../../i18n/pt-BR/channels";
import type { WhatsappConnection } from "./channelData";
import { EssentialChannels } from "./EssentialChannels";

const ORG = "org_channels_cards";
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

function connection(id: string, phone: string, state = "connected"): WhatsappConnection {
    return {
        integration: {
            id,
            agent_id: agent.id,
            kind: "whatsapp",
            status: "active",
            connection_state: state,
            version: 1,
            has_secret: true,
            configuration: { phone },
        },
        agent,
        department: null,
        phone,
        instance: `instance_${id}`,
        state,
        connected: state === "connected",
    };
}

function assistantLessConnection(
    id: string,
    phone: string,
    department: Department | null = DEPARTMENT,
    state = "connected",
): WhatsappConnection {
    return {
        integration: {
            id,
            agent_id: null,
            kind: "whatsapp",
            status: "active",
            connection_state: state,
            version: 1,
            has_secret: true,
            configuration: {
                phone,
                ...(department === null ? {} : { department_id: department.id }),
            },
        },
        agent: null,
        department,
        phone,
        instance: `instance_${id}`,
        state,
        connected: state === "connected",
    };
}

function mount(channels: WhatsappConnection[], onAddNumber: () => void = vi.fn()) {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/channels`]}>
            <Routes>
                <Route
                    path="/orgs/:orgId/channels"
                    element={
                        <EssentialChannels
                            orgId={ORG}
                            whatsappChannels={channels}
                            site={null}
                            matrix={null}
                            onManageWhatsapp={vi.fn()}
                            onReconnect={vi.fn()}
                            onAddNumber={onAddNumber}
                            onOpenSite={vi.fn()}
                            onCopySite={vi.fn()}
                            onOpenElement={vi.fn()}
                        />
                    }
                />
                <Route
                    path="/orgs/:orgId/agents/:agentId/*"
                    element={<LocationLabel label="agent route" />}
                />
                <Route
                    path="/orgs/:orgId/channels/whatsapp/connect"
                    element={<LocationLabel label="connect route" />}
                />
            </Routes>
        </MemoryRouter>,
    );
}

function LocationLabel({ label }: { label: string }) {
    const location = useLocation();
    return <output data-testid="where">{`${label} ${location.pathname}`}</output>;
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

describe("EssentialChannels assistant-less channels", () => {
    it("shows the no-assistant tag and department without an assistant chip", () => {
        mount([assistantLessConnection("int_less", "5521973900086")]);

        expect(screen.getByText("No assistant")).toBeInTheDocument();
        expect(screen.getByText("Department: Reception")).toBeInTheDocument();
        expect(document.querySelector(".poph-ch-agent")).toBeNull();
        expect(screen.queryByRole("button", { name: /Example assistant/ })).toBeNull();
        expect(screen.queryByTestId("where")).toBeNull();
    });

    it("shows the assistant-less channel in the formatted mobile line with the department", () => {
        mount([assistantLessConnection("int_less", "5521973900086")]);

        expect(
            document.querySelector(".poph-ch-card__mobile-line")?.textContent,
        ).toBe(
            "+55 (21) 97390-0086 · No assistant · Department: Reception",
        );
    });

    it("lists mixed channels with the no-assistant tag, department and the assistant tag", () => {
        mount([
            connection("int_1", "5521973900086"),
            assistantLessConnection("int_less", "+5511999999999"),
        ]);

        expect(screen.getByText("+55 (21) 97390-0086")).toBeInTheDocument();
        expect(screen.getByText("+55 (11) 99999-9999")).toBeInTheDocument();
        expect(screen.getByText("Example assistant")).toBeInTheDocument();
        expect(screen.getByText("No assistant")).toBeInTheDocument();
        expect(screen.getByText("Department: Reception")).toBeInTheDocument();
    });

    it("shows the assistant-less tag in Brazilian Portuguese", () => {
        act(() => setLocale("pt-BR"));
        mount([assistantLessConnection("int_less", "5521973900086")]);

        expect(screen.getByText(ptBRChannels.noAssistant)).toBeInTheDocument();
        expect(
            screen.getByText(
                ptBRChannels.departmentLabel.replace("{department}", "Reception"),
            ),
        ).toBeInTheDocument();
    });

    it("keeps the other-number action available for the assistant-less channel", () => {
        const onAddNumber = vi.fn();
        mount([assistantLessConnection("int_less", "5521973900086")], onAddNumber);

        fireEvent.click(screen.getByRole("button", { name: "Another number" }));
        expect(onAddNumber).toHaveBeenCalledTimes(1);
    });
});
