import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { setLocale } from "../../i18n";
import { channels as ptBRChannels } from "../../i18n/pt-BR/channels";
import { invalidateHomeData } from "../../components/shell/homeData";
import { ConsoleModeProvider } from "../../components/shell/mode";
import { FakeServer } from "../../testing/server";
import { ChannelsScreen } from "./ChannelsScreen";

const access = vi.hoisted(() => ({ canWrite: true }));

vi.mock("../../session/Session", () => ({
    useSession: () => ({ canWrite: access.canWrite, canAdmin: access.canWrite }),
}));

const ORG = "org_channels_empty";
const AGENT = "agent_channels_empty";

function agent(status: string) {
    return {
        id: AGENT,
        org_id: ORG,
        name: "Example assistant",
        slug: "example-assistant",
        description: "",
        status,
        default_department_id: null,
        human_handoff_department_id: null,
        version: 1,
        created_at: 1,
        updated_at: 1,
    };
}

const WHATSAPP = {
    id: "int_whatsapp",
    agent_id: AGENT,
    kind: "whatsapp",
    status: "active",
    connection_state: "connected",
    version: 1,
    has_secret: true,
    configuration: { phone: "+55 11 90000-0000" },
};

function serve(agents: ReturnType<typeof agent>[], integrations: unknown[] = []) {
    const server = new FakeServer();
    for (const item of agents) {
        server.respond("GET", `/admin/v1/orgs/${ORG}/agents/${item.id}/test-chat`, {
            status: 200,
            body: { items: [], next_cursor: null },
        });
    }
    server
        .respond("GET", `/admin/v1/orgs/${ORG}/integrations`, {
            status: 200,
            body: { items: integrations, next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
            status: 200,
            body: { items: agents, next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/knowledge`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/products`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/matrix/spaces`, { status: 200, body: { items: [] } })
        .respond("GET", `/admin/v1/orgs/${ORG}/matrix`, {
            status: 200,
            body: { enabled: false, connected: false, pending_failures: 0, updated_at: 1 },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/departments`, { status: 200, body: { items: [] } })
        .respond("GET", `/admin/v1/orgs/${ORG}`, {
            status: 200,
            body: {
                id: ORG,
                name: "Example company",
                slug: "example-company",
                status: "active",
                version: 1,
                config: {},
                created_at: 1,
                updated_at: 1,
            },
        })
        .install();
}

function Where() {
    const location = useLocation();
    return <output data-testid="where">{`${location.pathname}${location.search}`}</output>;
}

function mount() {
    render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/channels`]}>
            <ConsoleModeProvider>
                <Routes>
                    <Route path="/orgs/:orgId/channels" element={<ChannelsScreen />} />
                    <Route path="*" element={<Where />} />
                </Routes>
            </ConsoleModeProvider>
        </MemoryRouter>,
    );
}

afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    invalidateHomeData();
    access.canWrite = true;
    act(() => setLocale("en-US"));
});

describe("Channels screen empty state", () => {
    it("shows the connect invitation when the organization has an active assistant", async () => {
        serve([agent("active")]);
        mount();

        const region = await screen.findByRole("region", { name: "Connect your first channel" });
        fireEvent.click(within(region).getByRole("button", { name: "Connect channel" }));

        expect((await screen.findByTestId("where")).textContent).toBe(
            `/orgs/${ORG}/channels/whatsapp/connect?novo=1`,
        );
    });

    it("opens the WhatsApp flow from its row", async () => {
        serve([agent("active")]);
        mount();

        const region = await screen.findByRole("region", { name: "Connect your first channel" });
        fireEvent.click(within(region).getByRole("button", { name: /WhatsApp/ }));

        await waitFor(() => {
            expect(screen.getByTestId("where").textContent).toBe(
                `/orgs/${ORG}/channels/whatsapp/connect?novo=1`,
            );
        });
    });

    it("asks for an assistant when the organization has none and opens the creation flow", async () => {
        serve([]);
        mount();

        const region = await screen.findByRole("region", {
            name: "Create an assistant to connect channels",
        });
        expect(within(region).queryByRole("button", { name: /WhatsApp/ })).toBeNull();
        fireEvent.click(within(region).getByRole("button", { name: "Create assistant" }));

        expect((await screen.findByTestId("where")).textContent).toBe(`/orgs/${ORG}/agents/new`);
    });

    it("treats an organization with only paused assistants as having none", async () => {
        serve([agent("paused")]);
        mount();

        expect(
            await screen.findByRole("region", { name: "Create an assistant to connect channels" }),
        ).toBeInTheDocument();
    });

    it("hides the primary action from someone who cannot write", async () => {
        access.canWrite = false;
        serve([agent("active")]);
        mount();

        const region = await screen.findByRole("region", { name: "Connect your first channel" });
        expect(within(region).queryByRole("button")).toBeNull();
        expect(within(region).getByText("Ask an administrator to connect a channel.")).toBeInTheDocument();
    });

    it("renders in Brazilian Portuguese", async () => {
        act(() => setLocale("pt-BR"));
        serve([agent("active")]);
        mount();

        expect(await screen.findByRole("region", { name: ptBRChannels.emptyConnectTitle })).toBeInTheDocument();
    });

    it("shows only the title in the header, with a single connect action in the body", async () => {
        serve([agent("active")]);
        mount();

        await screen.findByRole("region", { name: "Connect your first channel" });
        expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1);
        expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Channels");
        expect(screen.queryByText("Where your service comes in and goes out")).toBeNull();
        expect(screen.queryByText(/^Service ·/)).toBeNull();
        expect(screen.getAllByRole("button", { name: "Connect channel" })).toHaveLength(1);
    });

    it("keeps the connect menu in the header once a channel exists, with Element inside it", async () => {
        serve([agent("active")], [WHATSAPP]);
        mount();

        const connect = await screen.findByRole("button", { name: /Connect channel/ });
        expect(screen.queryByRole("region", { name: "Connect your first channel" })).toBeNull();
        fireEvent.click(connect);
        expect(await screen.findByRole("menuitem", { name: /Matrix/ })).toBeInTheDocument();
        expect(screen.getByRole("menuitem", { name: /WhatsApp/ })).toBeInTheDocument();
    });

    it("hides the header connect menu from someone who cannot write", async () => {
        access.canWrite = false;
        serve([agent("active")], [WHATSAPP]);
        mount();

        await screen.findByRole("heading", { level: 1, name: "Channels" });
        await waitFor(() => {
            expect(screen.getByText("+55 (11) 90000-0000")).toBeInTheDocument();
        });
        expect(screen.queryByText("+55 11 90000-0000")).toBeNull();
        expect(screen.queryByRole("button", { name: /Connect channel/ })).toBeNull();
    });
});
