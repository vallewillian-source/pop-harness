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

const ORG = "org_channels_contacts";
const AGENT = "agent_channels_contacts";
const DEPARTMENT = "dept_reception";
const NOW = Date.UTC(2026, 11, 20, 15, 30, 0);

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

function integration(id: string, phone: string) {
    return {
        id,
        agent_id: AGENT,
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        has_secret: true,
        configuration: { phone },
    };
}

function serve() {
    return new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/contacts/sources`, {
            status: 200,
            body: {
                items: [
                    {
                        integration_id: "int_a",
                        label: "Fictional Store",
                        kind: "whatsapp",
                        personal: false,
                        status: "active",
                        connection_state: "connected",
                    },
                ],
            },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/contacts?`, {
            status: 200,
            body: {
                items: [
                    {
                        id: "ct_1",
                        name: "Alice Novak",
                        letter: "A",
                        phone: "5511900000001",
                        avatar_version: null,
                        origins: [
                            {
                                integration_id: "int_a",
                                label: "Fictional Store",
                                kind: "whatsapp",
                            },
                        ],
                        last_contact_at: NOW,
                    },
                ],
                total: 1,
                letters: [{ letter: "A", count: 1, offset: 0 }],
                sync: {
                    state: "ok",
                    last_completed_at: NOW,
                    total: 1,
                    hidden: 0,
                    error_code: null,
                },
            },
        })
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
            body: {
                items: [
                    integration("int_a", "5521973900086"),
                    integration("int_b", "+5511999999999"),
                ],
                next_cursor: null,
            },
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

describe("Channels screen contacts action", () => {
    it("shows Contacts only for channels returned by the sources route and opens the modal", async () => {
        const server = serve();
        mount();
        await screen.findByText("+55 (21) 97390-0086");

        await waitFor(() =>
            expect(
                within(row("int_a")).getByRole("button", { name: "Contacts" }),
            ).toBeInTheDocument(),
        );
        expect(within(row("int_b")).queryByRole("button", { name: "Contacts" })).toBeNull();

        fireEvent.click(within(row("int_a")).getByRole("button", { name: "Contacts" }));
        const dialog = await screen.findByRole("dialog", {
            name: "Contacts · Fictional Store",
        });
        expect(await within(dialog).findByText("Alice Novak")).toBeInTheDocument();
        const listCalls = server.callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`);
        expect(listCalls).toHaveLength(1);
        expect(listCalls[0]?.url).toContain("integration_id=int_a");
        expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/contacts/sources`)).toHaveLength(1);
    });
});
