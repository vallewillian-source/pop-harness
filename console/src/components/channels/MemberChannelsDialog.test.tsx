import { useState } from "react";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Agent } from "../../api/agents";
import type { Org } from "../../api/client";
import type { Integration } from "../../api/integrations";
import type { Department } from "../../api/structure";
import { clearPeopleCache } from "../../hooks/usePeople";
import { forceLocale, setLocale } from "../../i18n";
import { channels as enUSChannels } from "../../i18n/en-US/channels";
import { channels as ptBRChannels } from "../../i18n/pt-BR/channels";
import { FakeServer, apiError, type Call } from "../../testing/server";
import { invalidateHomeData } from "../shell/homeData";
import { MemberChannelsDialog } from "./MemberChannelsDialog";

const ORG = "org_member_channels";
const ACTOR = "user:alice";
const NAME = "Alice Souza";
const ASSISTANT_ID = "agent_1";
const DEPARTMENT_ID = "dept_reception";

const ORG_RECORD: Org = {
    id: ORG,
    name: "Aurora Clinic",
    slug: "aurora-clinic",
    status: "active",
    config: {},
    version: 1,
    created_at: 1,
    updated_at: 2,
};

const AGENT: Agent = {
    id: ASSISTANT_ID,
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

const DEPARTMENT: Department = {
    id: DEPARTMENT_ID,
    org_id: ORG,
    name: "Reception",
    description: "",
    status: "active",
    version: 1,
    created_at: 1,
    updated_at: 1,
};

type ManualStream = {
    stream: ReadableStream<Uint8Array>;
    push: (frame: string) => void;
};

function manualStream(): ManualStream {
    const encoder = new TextEncoder();
    let controller: ReadableStreamDefaultController<Uint8Array> | null = null;
    const stream = new ReadableStream<Uint8Array>({
        start(value) {
            controller = value;
        },
        cancel() {
            controller = null;
        },
    });
    return {
        stream,
        push: (frame) => controller?.enqueue(encoder.encode(frame)),
    };
}

function whatsappIntegration(
    id: string,
    overrides: Partial<Integration> = {},
): Integration {
    return {
        id,
        agent_id: null,
        owner_kind: "member",
        owner_actor_id: ACTOR,
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        has_secret: true,
        configuration: { phone: "5521973900086" },
        ...overrides,
    };
}

type World = {
    integrations: Integration[];
    stream: ManualStream;
    failList?: boolean;
};

type ServerHooks = {
    patch?: (
        id: string,
        body: Record<string, unknown>,
        call: Call,
    ) => { status: number; body?: unknown };
    disconnect?: (id: string, call: Call) => { status: number; body?: unknown };
};

function serve(world: World, hooks: ServerHooks = {}): FakeServer {
    const server = new FakeServer();
    const orgPath = `/admin/v1/orgs/${ORG}`;
    server.respond("GET", orgPath, (call) => {
        const url = new URL(call.url, "http://localhost");
        const pathname = url.pathname;
        if (pathname === orgPath) {
            return { status: 200, body: ORG_RECORD };
        }
        if (pathname === `${orgPath}/agents`) {
            return { status: 200, body: { items: [AGENT], next_cursor: null } };
        }
        if (pathname === `${orgPath}/departments`) {
            return { status: 200, body: { items: [DEPARTMENT], next_cursor: null } };
        }
        if (pathname === `${orgPath}/capabilities`) {
            return {
                status: 200,
                body: {
                    llm: { configured: false, default_model: "" },
                    search: { ready: false },
                    handoff: { native_tool: false },
                    contacts: { available: true },
                },
            };
        }
        if (pathname === `${orgPath}/members`) {
            const cursor = url.searchParams.get("cursor");
            if (cursor !== null) {
                return { status: 200, body: { items: [], next_cursor: null } };
            }
            return {
                status: 200,
                body: {
                    items: [
                        {
                            department_id: DEPARTMENT_ID,
                            actor_ids: [ACTOR, "user:bruno"],
                            actors: [
                                { actor_id: ACTOR, display_name: NAME },
                                { actor_id: "user:bruno", display_name: "Bruno Lima" },
                            ],
                        },
                    ],
                    next_cursor: null,
                },
            };
        }
        if (pathname === `${orgPath}/events`) {
            return { status: 200, stream: world.stream.stream };
        }
        if (pathname === `${orgPath}/integrations`) {
            if (world.failList === true) {
                return apiError(500, "internal_error", "integrations down");
            }
            const owner = url.searchParams.get("owner_actor_id");
            const items = world.integrations.filter(
                (item) => owner === null || item.owner_actor_id === owner,
            );
            return { status: 200, body: { items, next_cursor: null } };
        }
        if (
            pathname.startsWith(`${orgPath}/integrations/`) &&
            pathname.endsWith("/whatsapp/state")
        ) {
            const id = decodeURIComponent(pathname.split("/")[6] ?? "");
            const item = world.integrations.find((candidate) => candidate.id === id);
            const phone = item?.configuration?.["phone"];
            return {
                status: 200,
                body: {
                    state: item?.connection_state === "connected" ? "open" : "closed",
                    connection_state: item?.connection_state ?? "disconnected",
                    phone: typeof phone === "string" ? phone : null,
                },
            };
        }
        if (pathname.startsWith(`${orgPath}/integrations/`)) {
            const id = decodeURIComponent(pathname.split("/")[6] ?? "");
            const item = world.integrations.find((candidate) => candidate.id === id);
            if (item === undefined) {
                return apiError(404, "not_found", "integration not found");
            }
            return { status: 200, body: item };
        }
        if (pathname.includes("/instructions/current")) {
            return apiError(404, "not_found", "no instructions");
        }
        if (
            pathname.includes("/conversations") ||
            pathname.includes("/knowledge") ||
            pathname.includes("/products") ||
            pathname.endsWith("/turns")
        ) {
            return { status: 200, body: { items: [], next_cursor: null } };
        }
        return { status: 200, body: { items: [], next_cursor: null } };
    });
    server.respond("PATCH", `${orgPath}/integrations/`, (call) => {
        const pathname = new URL(call.url, "http://localhost").pathname;
        const id = decodeURIComponent(pathname.split("/")[6] ?? "");
        if (hooks.patch !== undefined) {
            return hooks.patch(
                id,
                (call.body ?? {}) as Record<string, unknown>,
                call,
            );
        }
        return apiError(500, "internal_error", "unexpected patch");
    });
    server.respond("POST", `${orgPath}/integrations/`, (call) => {
        const pathname = new URL(call.url, "http://localhost").pathname;
        const id = decodeURIComponent(pathname.split("/")[6] ?? "");
        if (hooks.disconnect !== undefined) {
            return hooks.disconnect(id, call);
        }
        world.integrations = world.integrations.map((item) =>
            item.id === id ? { ...item, connection_state: "disconnected" } : item,
        );
        return {
            status: 200,
            body: { connection_state: "disconnected", disconnected: true },
        };
    });
    return server.install();
}

function LocationProbe() {
    const location = useLocation();
    return (
        <div data-testid="where">{`${location.pathname}${location.search}`}</div>
    );
}

function Harness({
    actorId = ACTOR,
    name = NAME,
    onChanged,
}: {
    actorId?: string;
    name?: string;
    onChanged?: () => void;
}) {
    const [open, setOpen] = useState(true);
    return (
        <>
            <LocationProbe />
            <MemberChannelsDialog
                open={open}
                orgId={ORG}
                actorId={actorId}
                name={name}
                onOpenChange={setOpen}
                onChanged={onChanged}
            />
            <Routes>
                <Route path="/orgs/:orgId/usuarios" element={null} />
                <Route
                    path="/orgs/:orgId/channels/whatsapp/connect"
                    element={<div data-testid="wizard" />}
                />
            </Routes>
        </>
    );
}

function mountHarness(options: { actorId?: string; name?: string; onChanged?: () => void } = {}) {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/usuarios`]}>
            <Harness {...options} />
        </MemoryRouter>,
    );
}

function queryOf(where: string): URLSearchParams {
    return new URLSearchParams(where.split("?")[1] ?? "");
}

function ownerListCalls(server: FakeServer): Call[] {
    return server.calls.filter((call) => {
        if (call.method !== "GET") return false;
        const url = new URL(call.url, "http://localhost");
        return (
            url.pathname === `/admin/v1/orgs/${ORG}/integrations` &&
            url.searchParams.get("owner_actor_id") === ACTOR
        );
    });
}

afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    invalidateHomeData();
    clearPeopleCache();
    act(() => forceLocale("en-US"));
});

describe("MemberChannelsDialog list", () => {
    it("loads the person channels with the owner filter and renders phone, state and actions", async () => {
        const server = serve({
            stream: manualStream(),
            integrations: [
                whatsappIntegration("int_1"),
                whatsappIntegration("int_site", {
                    kind: "site",
                    configuration: { url: "https://example.com" },
                }),
                whatsappIntegration("int_other", { owner_actor_id: "user:bruno" }),
            ],
        });

        mountHarness();

        const dialog = await screen.findByRole("dialog", {
            name: "Channels of Alice Souza",
        });
        expect(
            within(dialog).getByText(
                "Conversations go to Alice Souza's Comigo, with no automatic reply.",
            ),
        ).toBeInTheDocument();
        expect(await within(dialog).findByText("+55 (21) 97390-0086")).toBeInTheDocument();
        expect(within(dialog).getByText("Connected")).toBeInTheDocument();
        expect(within(dialog).getByRole("button", { name: "Manage" })).toBeInTheDocument();
        expect(
            within(dialog).getByRole("button", { name: "Change device" }),
        ).toBeInTheDocument();
        expect(
            within(dialog).getByRole("button", { name: "Disconnect" }),
        ).toBeInTheDocument();
        expect(within(dialog).queryByText(/example\.com/)).toBeNull();
        expect(dialog.querySelectorAll("[data-integration-id]")).toHaveLength(1);
        const filtered = ownerListCalls(server);
        expect(filtered).toHaveLength(1);
        expect(
            new URL(filtered[0]?.url ?? "", "http://localhost").searchParams.get(
                "limit",
            ),
        ).toBe("200");
        expect(
            server.callsFor("GET", "/unread-counts"),
        ).toHaveLength(0);
    });

    it("shows the empty state and opens the connect wizard with the person preselected", async () => {
        serve({
            stream: manualStream(),
            integrations: [
                whatsappIntegration("int_other", { owner_actor_id: "user:bruno" }),
            ],
        });
        const user = userEvent.setup();

        mountHarness();
        const dialog = await screen.findByRole("dialog", {
            name: "Channels of Alice Souza",
        });
        expect(
            await within(dialog).findByText("No channels of Alice Souza yet"),
        ).toBeInTheDocument();
        expect(
            within(dialog).getByText(
                "Connect a WhatsApp number so Alice Souza's conversations land in Comigo, with no automatic reply.",
            ),
        ).toBeInTheDocument();

        await user.click(
            within(dialog).getByRole("button", { name: "Connect WhatsApp" }),
        );
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        expect(screen.getByTestId("wizard")).toBeInTheDocument();
        const where = screen.getByTestId("where").textContent ?? "";
        expect(where.startsWith(`/orgs/${ORG}/channels/whatsapp/connect?`)).toBe(true);
        const query = queryOf(where);
        expect(query.get("owner")).toBe(ACTOR);
        expect(query.get("novo")).toBe("1");
        expect(query.get("from")).toBe("team");
    });

    it("renders attention and danger states and keeps an unknown state raw", async () => {
        serve({
            stream: manualStream(),
            integrations: [
                whatsappIntegration("int_scan", {
                    connection_state: "awaiting_scan",
                    configuration: { phone: "5511999990001" },
                }),
                whatsappIntegration("int_connecting", {
                    connection_state: "connecting",
                    configuration: { phone: "5511999990002" },
                }),
                whatsappIntegration("int_off", {
                    connection_state: "disconnected",
                    configuration: { phone: "5511999990003" },
                }),
                whatsappIntegration("int_raw", {
                    connection_state: "paused",
                    configuration: {},
                }),
            ],
        });

        mountHarness();
        const dialog = await screen.findByRole("dialog", {
            name: "Channels of Alice Souza",
        });

        expect(await within(dialog).findByText("Waiting for scan")).toBeInTheDocument();
        expect(within(dialog).getByText("Connecting")).toBeInTheDocument();
        expect(within(dialog).getByText("Disconnected")).toBeInTheDocument();
        expect(within(dialog).getByText("paused")).toBeInTheDocument();
        expect(within(dialog).getByText("number not registered")).toBeInTheDocument();
    });

    it("shows an error with a retry that reloads the list", async () => {
        const world: World = {
            stream: manualStream(),
            integrations: [whatsappIntegration("int_1")],
            failList: true,
        };
        serve(world);
        const user = userEvent.setup();

        mountHarness();
        const dialog = await screen.findByRole("dialog", {
            name: "Channels of Alice Souza",
        });
        expect(
            await within(dialog).findByText("I couldn't load the channels"),
        ).toBeInTheDocument();
        expect(within(dialog).getByText("integrations down")).toBeInTheDocument();

        world.failList = false;
        await user.click(within(dialog).getByRole("button", { name: "Try again" }));
        expect(await within(dialog).findByText("+55 (21) 97390-0086")).toBeInTheDocument();
    });

    it("navigates to the replace-device wizard path from Change device", async () => {
        serve({
            stream: manualStream(),
            integrations: [whatsappIntegration("int_1", { version: 4 })],
        });
        const user = userEvent.setup();

        mountHarness();
        const dialog = await screen.findByRole("dialog", {
            name: "Channels of Alice Souza",
        });
        await within(dialog).findByText("+55 (21) 97390-0086");
        await user.click(
            within(dialog).getByRole("button", { name: "Change device" }),
        );

        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        const where = screen.getByTestId("where").textContent ?? "";
        expect(where.startsWith(`/orgs/${ORG}/channels/whatsapp/connect?`)).toBe(true);
        const query = queryOf(where);
        expect(query.get("integration")).toBe("int_1");
        expect(query.get("passo")).toBe("2");
        expect(query.get("trocar")).toBe("1");
        expect(query.get("from")).toBe("team");
    });

    it("translates the modal and actions in Brazilian Portuguese", async () => {
        act(() => setLocale("pt-BR"));
        serve({
            stream: manualStream(),
            integrations: [whatsappIntegration("int_1")],
        });

        mountHarness();
        const dialog = await screen.findByRole("dialog", {
            name: ptBRChannels.memberChannelsTitle.replace("{name}", NAME),
        });
        await within(dialog).findByText("+55 (21) 97390-0086");
        expect(
            within(dialog).getByRole("button", { name: ptBRChannels.manage }),
        ).toBeInTheDocument();
        expect(
            within(dialog).getByRole("button", {
                name: ptBRChannels.memberChannelsChangeDevice,
            }),
        ).toBeInTheDocument();
        expect(
            within(dialog).getByRole("button", {
                name: ptBRChannels.memberChannelsDisconnect,
            }),
        ).toBeInTheDocument();
        expect(within(dialog).getByText(ptBRChannels.statusConnected)).toBeInTheDocument();
    });
});

describe("MemberChannelsDialog disconnect", () => {
    it("opens the confirmation with the member bullet, sends the version and refreshes on success", async () => {
        const world: World = {
            stream: manualStream(),
            integrations: [whatsappIntegration("int_1", { version: 3 })],
        };
        let attempts = 0;
        const server = serve(world, {
            disconnect: (id) => {
                attempts += 1;
                if (attempts === 1) {
                    return apiError(502, "evolution_unavailable", "evolution down");
                }
                world.integrations = world.integrations.map((item) =>
                    item.id === id
                        ? { ...item, connection_state: "disconnected", version: 4 }
                        : item,
                );
                return {
                    status: 200,
                    body: { connection_state: "disconnected", disconnected: true },
                };
            },
        });
        const onChanged = vi.fn();
        const user = userEvent.setup();

        mountHarness({ onChanged });
        const dialog = await screen.findByRole("dialog", {
            name: "Channels of Alice Souza",
        });
        await within(dialog).findByText("+55 (21) 97390-0086");
        expect(within(dialog).getByText("Connected")).toBeInTheDocument();

        await user.click(within(dialog).getByRole("button", { name: "Disconnect" }));
        const confirm = await screen.findByRole("dialog", {
            name: "Disconnect WhatsApp +55 (21) 97390-0086?",
        });
        expect(
            within(confirm).getByText(
                "Messages to this number will stop reaching Alice Souza's Comigo right away.",
            ),
        ).toBeInTheDocument();
        expect(
            within(confirm).getByText("The other numbers keep working."),
        ).toBeInTheDocument();

        await user.click(
            within(confirm).getByRole("button", { name: "Disconnect WhatsApp" }),
        );
        expect(await within(confirm).findByText("evolution down")).toBeInTheDocument();
        expect(
            within(confirm).getByText("I couldn't disconnect WhatsApp"),
        ).toBeInTheDocument();
        expect(confirm).toBeInTheDocument();
        expect(
            server.callsFor(
                "POST",
                `/admin/v1/orgs/${ORG}/integrations/int_1/whatsapp/disconnect`,
            ),
        ).toHaveLength(1);

        await user.click(
            within(confirm).getByRole("button", { name: "Disconnect WhatsApp" }),
        );
        await waitFor(() =>
            expect(
                server.callsFor(
                    "POST",
                    `/admin/v1/orgs/${ORG}/integrations/int_1/whatsapp/disconnect`,
                ),
            ).toHaveLength(2),
        );
        await waitFor(() =>
            expect(
                screen.queryByRole("dialog", {
                    name: "Disconnect WhatsApp +55 (21) 97390-0086?",
                }),
            ).toBeNull(),
        );
        const calls = server.callsFor(
            "POST",
            `/admin/v1/orgs/${ORG}/integrations/int_1/whatsapp/disconnect`,
        );
        expect(calls[0]?.headers["if-match"]).toBe("3");
        expect(calls[1]?.headers["if-match"]).toBe("3");
        expect(await within(dialog).findByText("WhatsApp disconnected.")).toBeInTheDocument();
        expect(within(dialog).getByText("Disconnected")).toBeInTheDocument();
        await waitFor(() => expect(onChanged).toHaveBeenCalled());
        expect(ownerListCalls(server).length).toBeGreaterThanOrEqual(2);
    });
});

describe("MemberChannelsDialog manage drawer", () => {
    it("opens the WhatsApp drawer for the channel and saves an owner change", async () => {
        const world: World = {
            stream: manualStream(),
            integrations: [whatsappIntegration("int_1", { version: 2 })],
        };
        const server = serve(world, {
            patch: (id, body) => {
                const current = world.integrations.find((item) => item.id === id);
                if (current === undefined) {
                    return apiError(404, "not_found", "integration not found");
                }
                const updated: Integration = {
                    ...current,
                    agent_id: String(body["agent_id"] ?? ""),
                    owner_kind: "agent",
                    owner_actor_id: null,
                    version: current.version + 1,
                };
                world.integrations = world.integrations.map((item) =>
                    item.id === id ? updated : item,
                );
                return { status: 200, body: updated };
            },
        });
        const onChanged = vi.fn();
        const user = userEvent.setup();

        mountHarness({ onChanged });
        const dialog = await screen.findByRole("dialog", {
            name: "Channels of Alice Souza",
        });
        await within(dialog).findByText("+55 (21) 97390-0086");
        await user.click(within(dialog).getByRole("button", { name: "Manage" }));

        const drawer = await screen.findByRole("dialog", {
            name: "Manage WhatsApp · +55 (21) 97390-0086",
        });
        const select = within(drawer).getByRole("combobox", { name: "Answered by" });
        expect(select).toHaveValue(`member:${ACTOR}`);
        expect(within(drawer).queryByText("Answer messages automatically")).toBeNull();
        expect(
            within(drawer).queryByText("Technical details"),
        ).toBeNull();
        await within(drawer).findByRole("option", { name: "Example assistant" });

        await user.selectOptions(select, `agent:${ASSISTANT_ID}`);
        expect(
            within(drawer).getByText("Answer messages automatically"),
        ).toBeInTheDocument();
        await user.click(
            within(drawer).getByRole("button", { name: "Save changes" }),
        );
        const confirm = await screen.findByRole("dialog", {
            name: "Change who answers this number?",
        });
        await user.click(
            within(confirm).getByRole("button", { name: "Confirm change" }),
        );

        await waitFor(() =>
            expect(
                server.callsFor(
                    "PATCH",
                    `/admin/v1/orgs/${ORG}/integrations/int_1`,
                ),
            ).toHaveLength(1),
        );
        const call = server.callsFor(
            "PATCH",
            `/admin/v1/orgs/${ORG}/integrations/int_1`,
        )[0];
        expect(call?.headers["if-match"]).toBe("2");
        expect(call?.body).toEqual({ agent_id: ASSISTANT_ID });
        await waitFor(() => expect(onChanged).toHaveBeenCalled());
        await waitFor(() => expect(ownerListCalls(server).length).toBeGreaterThanOrEqual(2));
        expect(
            await within(dialog).findByText("No channels of Alice Souza yet"),
        ).toBeInTheDocument();
    });

    it("closes the drawer and opens the disconnect confirmation from the drawer action", async () => {
        serve({
            stream: manualStream(),
            integrations: [whatsappIntegration("int_1", { version: 5 })],
        });
        const user = userEvent.setup();

        mountHarness();
        const dialog = await screen.findByRole("dialog", {
            name: "Channels of Alice Souza",
        });
        await within(dialog).findByText("+55 (21) 97390-0086");
        await user.click(within(dialog).getByRole("button", { name: "Manage" }));
        const drawer = await screen.findByRole("dialog", {
            name: "Manage WhatsApp · +55 (21) 97390-0086",
        });

        await user.click(
            within(drawer).getByRole("button", { name: "Disconnect WhatsApp" }),
        );
        await waitFor(() =>
            expect(
                screen.queryByRole("dialog", {
                    name: "Manage WhatsApp · +55 (21) 97390-0086",
                }),
            ).toBeNull(),
        );
        const confirm = await screen.findByRole("dialog", {
            name: "Disconnect WhatsApp +55 (21) 97390-0086?",
        });
        expect(
            within(confirm).getByText(
                "Messages to this number will stop reaching Alice Souza's Comigo right away.",
            ),
        ).toBeInTheDocument();
    });

    it("navigates to the replace-device wizard from the drawer Change device action", async () => {
        serve({
            stream: manualStream(),
            integrations: [whatsappIntegration("int_1")],
        });
        const user = userEvent.setup();

        mountHarness();
        const dialog = await screen.findByRole("dialog", {
            name: "Channels of Alice Souza",
        });
        await within(dialog).findByText("+55 (21) 97390-0086");
        await user.click(within(dialog).getByRole("button", { name: "Manage" }));
        const drawer = await screen.findByRole("dialog", {
            name: "Manage WhatsApp · +55 (21) 97390-0086",
        });
        await user.click(
            within(drawer).getByRole("button", { name: "Change device (QR)" }),
        );

        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        const where = screen.getByTestId("where").textContent ?? "";
        const query = queryOf(where);
        expect(where.startsWith(`/orgs/${ORG}/channels/whatsapp/connect?`)).toBe(true);
        expect(query.get("integration")).toBe("int_1");
        expect(query.get("passo")).toBe("2");
        expect(query.get("trocar")).toBe("1");
        expect(query.get("from")).toBe("team");
    });
});

describe("MemberChannelsDialog live refresh", () => {
    it("refreshes the list on an integration.updated org event while open", async () => {
        const world: World = {
            stream: manualStream(),
            integrations: [
                whatsappIntegration("int_1", {
                    connection_state: "disconnected",
                    configuration: { phone: "5511999990000" },
                }),
            ],
        };
        const server = serve(world);
        const onChanged = vi.fn();

        mountHarness({ onChanged });
        const dialog = await screen.findByRole("dialog", {
            name: "Channels of Alice Souza",
        });
        expect(await within(dialog).findByText("+55 (11) 99999-0000")).toBeInTheDocument();
        expect(within(dialog).getByText("Disconnected")).toBeInTheDocument();
        expect(ownerListCalls(server)).toHaveLength(1);

        world.integrations = [
            whatsappIntegration("int_1", {
                connection_state: "connected",
                version: 2,
                configuration: { phone: "5511999990000" },
            }),
            whatsappIntegration("int_2", {
                connection_state: "connected",
                configuration: { phone: "5521973900086" },
            }),
        ];
        act(() => {
            world.stream.push(
                'id: 7\nevent: integration.updated\ndata: {"integration_id":"int_1","version":2}\n\n',
            );
        });

        expect(await within(dialog).findByText("+55 (21) 97390-0086")).toBeInTheDocument();
        expect(within(dialog).getAllByText("Connected")).toHaveLength(2);
        expect(dialog.querySelectorAll("[data-integration-id]")).toHaveLength(2);
        await waitFor(() => expect(ownerListCalls(server).length).toBeGreaterThanOrEqual(2));
        expect(onChanged).toHaveBeenCalled();
    });
});

describe("MemberChannelsDialog loading", () => {
    it("shows a loading state while the list request is pending", async () => {
        vi.stubGlobal("fetch", vi.fn(() => new Promise<Response>(() => undefined)));

        mountHarness();
        const dialog = await screen.findByRole("dialog", {
            name: "Channels of Alice Souza",
        });
        const status = within(dialog).getByRole("status");
        expect(status).toHaveAttribute("aria-busy", "true");
    });
});

describe("MemberChannelsDialog visibility", () => {
    it("does not load or render anything while closed", async () => {
        const server = serve({
            stream: manualStream(),
            integrations: [whatsappIntegration("int_1")],
        });

        render(
            <MemoryRouter initialEntries={[`/orgs/${ORG}/usuarios`]}>
                <MemberChannelsDialog
                    open={false}
                    orgId={ORG}
                    actorId={ACTOR}
                    name={NAME}
                    onOpenChange={vi.fn()}
                />
            </MemoryRouter>,
        );

        expect(screen.queryByRole("dialog")).toBeNull();
        await act(async () => {
            await Promise.resolve();
        });
        expect(server.calls).toHaveLength(0);
        expect(enUSChannels.memberChannelsTitle.replace("{name}", NAME)).toBe(
            "Channels of Alice Souza",
        );
    });
});
