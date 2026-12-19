import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { invalidateHomeData } from "../../components/shell/homeData";
import { ConsoleModeProvider } from "../../components/shell/mode";
import { clearPeopleCache } from "../../hooks/usePeople";
import { FakeServer } from "../../testing/server";
import { ChannelsScreen } from "./ChannelsScreen";

vi.mock("../../session/Session", () => ({
    useSession: () => ({ canWrite: true, canAdmin: true }),
}));

const ORG = "org_channels_multiple";
const AGENT = "agent_multiple";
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
    options: {
        state?: string;
        phone?: string | null;
        agentId?: string | null;
        version?: number;
        ownerKind?: string;
        ownerActorId?: string | null;
        configuration?: Record<string, unknown>;
    } = {},
) {
    const agentId = options.agentId === undefined ? AGENT : options.agentId;
    return {
        id,
        agent_id: agentId,
        owner_kind: options.ownerKind,
        owner_actor_id: options.ownerActorId ?? null,
        kind: "whatsapp",
        status: "active",
        connection_state: options.state ?? "connected",
        version: options.version ?? 1,
        has_secret: true,
        configuration:
            options.configuration ??
            (options.phone === undefined
                ? { phone: "5521973900086" }
                : options.phone === null
                  ? {}
                  : { phone: options.phone }),
    };
}

function serve(integrations: ReturnType<typeof integration>[]) {
    return new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/members`, {
            status: 200,
            body: {
                items: [
                    {
                        department_id: DEPARTMENT,
                        actor_ids: ["user:alice"],
                        actors: [{ actor_id: "user:alice", display_name: "Alice Souza" }],
                    },
                ],
                next_cursor: null,
            },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/integrations`, {
            status: 200,
            body: { items: integrations, next_cursor: null },
        })
        .respond("POST", `/admin/v1/orgs/${ORG}/integrations/`, {
            status: 200,
            body: { connection_state: "disconnected", disconnected: true },
        })
        .respond("DELETE", `/admin/v1/orgs/${ORG}/integrations/`, {
            status: 200,
            body: { deleted: true },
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
        .respond("GET", `/admin/v1/orgs/${ORG}/matrix/spaces`, {
            status: 200,
            body: { items: [] },
        })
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

function row(id: string): HTMLElement {
    const element = document.querySelector(`[data-integration-id="${id}"]`);
    if (!(element instanceof HTMLElement)) throw new Error(`missing row ${id}`);
    return element;
}

afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    invalidateHomeData();
    clearPeopleCache();
});

describe("Channels screen with several numbers", () => {
    it("disconnects only the chosen number through its own integration route", async () => {
        const server = serve([
            integration("int_a", { phone: "5521973900086", version: 3 }),
            integration("int_b", { phone: "+5511999999999", version: 4 }),
            integration("int_c", {
                phone: "+5511888888888",
                agentId: null,
                version: 5,
                configuration: { phone: "+5511888888888", department_id: DEPARTMENT },
            }),
        ]);
        mount();

        await screen.findByText("+55 (11) 99999-9999");
        fireEvent.click(
            within(row("int_b")).getByRole("button", { name: "Disconnect WhatsApp" }),
        );
        const dialog = await screen.findByRole("dialog", {
            name: "Disconnect WhatsApp +55 (11) 99999-9999?",
        });
        expect(
            within(dialog).getByText("The other numbers keep working."),
        ).toBeInTheDocument();
        fireEvent.click(within(dialog).getByRole("button", { name: "Disconnect WhatsApp" }));

        await waitFor(() => {
            expect(
                server.callsFor("POST", `/admin/v1/orgs/${ORG}/integrations/int_b/whatsapp/disconnect`),
            ).toHaveLength(1);
        });
        const disconnects = server.calls.filter(
            (call) => call.method === "POST" && call.url.includes("/whatsapp/disconnect"),
        );
        expect(disconnects).toHaveLength(1);
        expect(disconnects[0]?.url).toContain(`/integrations/int_b/whatsapp/disconnect`);
        expect(disconnects[0]?.headers["if-match"]).toBe("4");
    });

    it("shows the member chip, names the member holder and disconnects only its own number", async () => {
        const server = serve([
            integration("int_member", {
                agentId: null,
                ownerKind: "member",
                ownerActorId: "user:alice",
                phone: "5521973900086",
                version: 6,
            }),
            integration("int_a", { phone: "+5521973900086", version: 3 }),
        ]);
        mount();

        await screen.findByText("Alice Souza");
        expect(document.querySelector(".poph-ch-member .sofa-avatar")).not.toBeNull();
        expect(
            within(row("int_a")).getByText(
                "+55 (21) 97390-0086 is already connected to Alice Souza's WhatsApp. Each number can have only one assistant.",
            ),
        ).toBeInTheDocument();
        fireEvent.click(
            within(row("int_member")).getByRole("button", { name: "Disconnect this number" }),
        );
        const dialog = await screen.findByRole("dialog", {
            name: "Disconnect WhatsApp +55 (21) 97390-0086?",
        });
        expect(
            within(dialog).getByText(
                "Messages to this number will stop reaching Alice Souza's Comigo right away.",
            ),
        ).toBeInTheDocument();
        fireEvent.click(within(dialog).getByRole("button", { name: "Disconnect WhatsApp" }));

        await waitFor(() => {
            expect(
                server.callsFor(
                    "POST",
                    `/admin/v1/orgs/${ORG}/integrations/int_member/whatsapp/disconnect`,
                ),
            ).toHaveLength(1);
        });
        expect(
            server.callsFor(
                "POST",
                `/admin/v1/orgs/${ORG}/integrations/int_a/whatsapp/disconnect`,
            ),
        ).toHaveLength(0);
    });

    it("shows No owner with Choose owner and opens the drawer for that channel", async () => {
        serve([
            integration("int_ownerless", {
                agentId: null,
                ownerKind: "none",
                phone: "+5511999999999",
                configuration: {
                    phone: "+5511999999999",
                    department_id: DEPARTMENT,
                },
            }),
            integration("int_a", { phone: "5521973900086" }),
        ]);
        mount();

        await screen.findByText("No owner");
        fireEvent.click(within(row("int_ownerless")).getByRole("button", { name: "Choose owner" }));
        const drawer = await screen.findByRole("dialog");
        expect(
            within(drawer).getByRole("combobox", { name: "Answered by" }),
        ).toBeInTheDocument();
    });

    it("continues an unfinished connection through the integration route", async () => {
        serve([
            integration("int_a", { phone: "5521973900086" }),
            integration("int_pending", {
                state: "connecting",
                phone: null,
                version: 7,
            }),
        ]);
        mount();

        await screen.findByText("Unfinished connection");
        fireEvent.click(within(row("int_pending")).getByRole("button", { name: "Continue" }));

        expect((await screen.findByTestId("where")).textContent).toBe(
            `/orgs/${ORG}/channels/whatsapp/connect?integration=int_pending&passo=2`,
        );
    });

    it("discards an unfinished connection after confirmation and deletes its integration", async () => {
        const server = serve([
            integration("int_a", { phone: "5521973900086" }),
            integration("int_pending", {
                state: "connecting",
                phone: null,
                version: 7,
            }),
        ]);
        mount();

        await screen.findByText("Unfinished connection");
        fireEvent.click(within(row("int_pending")).getByRole("button", { name: "Discard" }));
        const dialog = await screen.findByRole("dialog", {
            name: "Discard this connection?",
        });
        expect(
            within(dialog).getByText(
                "The number was not connected yet. The connection will be deleted.",
            ),
        ).toBeInTheDocument();
        expect(server.callsFor("DELETE", "/integrations/")).toHaveLength(0);
        fireEvent.click(within(dialog).getByRole("button", { name: "Discard" }));

        await waitFor(() => {
            expect(server.callsFor("DELETE", "/integrations/")).toHaveLength(1);
        });
        const deletes = server.calls.filter((call) => call.method === "DELETE");
        expect(deletes).toHaveLength(1);
        expect(deletes[0]?.url).toContain(`/admin/v1/orgs/${ORG}/integrations/int_pending`);
    });
});
