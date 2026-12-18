import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { invalidateHomeData } from "../../components/shell/homeData";
import { ConsoleModeProvider } from "../../components/shell/mode";
import { setLocale } from "../../i18n";
import { FakeServer } from "../../testing/server";
import { ChannelsScreen } from "./ChannelsScreen";

const access = vi.hoisted(() => ({ canWrite: true }));

vi.mock("../../session/Session", () => ({
    useSession: () => ({ canWrite: access.canWrite, canAdmin: access.canWrite }),
}));

const ORG = "org_channels_assistantless";
const AGENT = "agent_channels_assistantless";
const DEPARTMENT = "dept_reception";

function agent() {
    return {
        id: AGENT,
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
}

function integration(
    id: string,
    state: string,
    options: { agentId?: string | null; phone?: string } = {},
) {
    const agentId = options.agentId === undefined ? null : options.agentId;
    return {
        id,
        agent_id: agentId,
        kind: "whatsapp",
        status: "active",
        connection_state: state,
        version: 7,
        has_secret: true,
        configuration: {
            phone: options.phone ?? "5521973900086",
            ...(agentId === null ? { department_id: DEPARTMENT } : {}),
        },
    };
}

function serve(integrations: ReturnType<typeof integration>[]) {
    return new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/integrations`, {
            status: 200,
            body: { items: integrations, next_cursor: null },
        })
        .respond("POST", `/admin/v1/orgs/${ORG}/integrations/int_less/whatsapp/disconnect`, {
            status: 200,
            body: { connection_state: "disconnected", disconnected: true },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/agents/${AGENT}/test-chat`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
            status: 200,
            body: { items: [agent()], next_cursor: null },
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
        .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
            status: 200,
            body: {
                items: [
                    {
                        id: DEPARTMENT,
                        org_id: ORG,
                        name: "Reception",
                        description: "",
                        status: "active",
                        version: 1,
                        created_at: 1,
                        updated_at: 1,
                    },
                ],
            },
        })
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

describe("Channels screen assistant-less channel", () => {
    it("reconnects an assistant-less channel with the no-assistant query", async () => {
        serve([integration("int_less", "disconnected")]);
        mount();

        expect(await screen.findByText("Department: Reception")).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: "Reconnect" }));

        expect((await screen.findByTestId("where")).textContent).toBe(
            `/orgs/${ORG}/channels/whatsapp/connect?integration=int_less&passo=2`,
        );
    });

    it("changes the device of an assistant-less channel through the integration query", async () => {
        serve([integration("int_less", "connected")]);
        mount();

        await screen.findByText("Department: Reception");
        fireEvent.click(screen.getByRole("button", { name: "Manage" }));
        const drawer = await screen.findByRole("dialog");
        fireEvent.click(within(drawer).getByRole("button", { name: "Change device (QR)" }));

        expect((await screen.findByTestId("where")).textContent).toBe(
            `/orgs/${ORG}/channels/whatsapp/connect?integration=int_less&passo=2&trocar=1`,
        );
    });

    it("reconnects a channel with an assistant through the integration query", async () => {
        serve([
            integration("int_assisted", "disconnected", {
                agentId: AGENT,
                phone: "+5511999999999",
            }),
        ]);
        mount();

        expect(await screen.findByText("Example assistant")).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: "Reconnect" }));

        expect((await screen.findByTestId("where")).textContent).toBe(
            `/orgs/${ORG}/channels/whatsapp/connect?integration=int_assisted&passo=2`,
        );
    });

    it("opens another number with the new-number intent", async () => {
        serve([
            integration("int_assisted", "connected", {
                agentId: AGENT,
                phone: "+5511999999999",
            }),
        ]);
        mount();

        expect(await screen.findByText("Example assistant")).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: "Another number" }));

        expect((await screen.findByTestId("where")).textContent).toBe(
            `/orgs/${ORG}/channels/whatsapp/connect?novo=1`,
        );
    });

    it("disconnects an assistant-less channel through the organization route", async () => {
        const server = serve([integration("int_less", "connected")]);
        mount();

        await screen.findByText("Department: Reception");
        fireEvent.click(screen.getByRole("button", { name: "Manage" }));
        const drawer = await screen.findByRole("dialog");
        fireEvent.click(within(drawer).getByRole("button", { name: "Disconnect WhatsApp" }));

        const dialog = await screen.findByRole("dialog", { name: /Disconnect WhatsApp/ });
        expect(
            within(dialog).getByText(
                "Messages to this number will stop reaching Conversations right away.",
            ),
        ).toBeInTheDocument();
        fireEvent.click(within(dialog).getByRole("button", { name: "Disconnect WhatsApp" }));

        await waitFor(() => {
            expect(
                server.callsFor(
                    "POST",
                    `/admin/v1/orgs/${ORG}/integrations/int_less/whatsapp/disconnect`,
                ),
            ).toHaveLength(1);
        });
        const calls = server.callsFor(
            "POST",
            `/admin/v1/orgs/${ORG}/integrations/int_less/whatsapp/disconnect`,
        );
        expect(calls[0]?.method).toBe("POST");
        expect(calls[0]?.headers["if-match"]).toBe("7");
        expect(
            server.calls.filter(
                (call) => call.method !== "GET" && call.url.includes("/agents/"),
            ),
        ).toHaveLength(0);
    });
});
