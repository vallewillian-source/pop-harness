import { StrictMode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { invalidateHomeData } from "../../components/shell/homeData";
import { ConsoleModeProvider } from "../../components/shell/mode";
import {
    createExtensionRegistry,
    ExtensionProvider,
    type ExtensionRegistry,
} from "../../extensions/registry";
import { clearPeopleCache } from "../../hooks/usePeople";
import { setLocale } from "../../i18n";
import { channels as ptBRChannels } from "../../i18n/pt-BR/channels";
import { whatsapp as ptBRWhatsapp } from "../../i18n/pt-BR/whatsapp";
import { FakeServer, apiError, type Call } from "../../testing/server";
import { ConnectWhatsapp } from "./ConnectWhatsapp";

const access = vi.hoisted(() => ({ canWrite: true }));

vi.mock("../../session/Session", () => ({
    useSession: () => ({ canWrite: access.canWrite, canAdmin: access.canWrite }),
}));

vi.mock("../../ui/UiConfigProvider", () => ({
    useUiConfig: () => ({
        pop_auth: true,
        auth_mode: "external",
        token_param: "token",
        theme: {},
    }),
    useUiConfigReady: () => true,
}));

const ORG = "org_connect_whatsapp";
const AGENT = "agent_connect_whatsapp";

function agentFixture() {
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

type IntegrationFixture = {
    id: string;
    agent_id: string | null;
    owner_actor_id?: string | null;
    owner_kind?: string;
    kind: string;
    status: string;
    connection_state: string;
    version: number;
    has_secret: boolean;
    configuration: Record<string, unknown>;
};

function integrationFixture(
    id: string,
    connectionState: string,
    phone?: string,
): IntegrationFixture {
    return {
        id,
        agent_id: AGENT,
        kind: "whatsapp",
        status: "active",
        connection_state: connectionState,
        version: 1,
        has_secret: true,
        configuration: phone === undefined ? {} : { phone },
    };
}

function assistantlessIntegration(
    id: string,
    connectionState: string,
    options: { phone?: string; departmentId?: string; version?: number } = {},
): IntegrationFixture {
    return {
        id,
        agent_id: null,
        kind: "whatsapp",
        status: "active",
        connection_state: connectionState,
        version: options.version ?? 1,
        has_secret: true,
        configuration: {
            ...(options.phone === undefined ? {} : { phone: options.phone }),
            ...(options.departmentId === undefined
                ? {}
                : { department_id: options.departmentId }),
        },
    };
}

const RECEPTION = "dept_reception";
const BILLING = "dept_billing";

function channelIntegration(
    id: string,
    agentId: string | null,
    connectionState: string,
    options: {
        phone?: string;
        departmentId?: string;
        version?: number;
        ownerActorId?: string;
    } = {},
): IntegrationFixture {
    return {
        id,
        agent_id: agentId,
        owner_actor_id: options.ownerActorId ?? null,
        owner_kind:
            options.ownerActorId !== undefined
                ? "member"
                : agentId === null
                  ? "none"
                  : "agent",
        kind: "whatsapp",
        status: "active",
        connection_state: connectionState,
        version: options.version ?? 1,
        has_secret: true,
        configuration: {
            ...(options.phone === undefined ? {} : { phone: options.phone }),
            ...(options.departmentId === undefined
                ? {}
                : { department_id: options.departmentId }),
        },
    };
}

function memberIntegration(
    id: string,
    connectionState: string,
    ownerActorId: string,
    options: { phone?: string; version?: number } = {},
): IntegrationFixture {
    return channelIntegration(id, null, connectionState, {
        phone: options.phone,
        version: options.version,
        ownerActorId,
    });
}

function memberGroup(people: { actorId: string; name: string }[]) {
    return {
        department_id: "dept_people",
        actor_ids: people.map((person) => person.actorId),
        actors: people.map((person) => ({
            actor_id: person.actorId,
            display_name: person.name,
        })),
    };
}

function queryParam(where: string, name: string): string | null {
    const query = where.includes("?") ? where.slice(where.indexOf("?")) : "";
    return new URLSearchParams(query).get(name);
}

function departmentFixture(id: string, name: string, status = "active") {
    return {
        id,
        org_id: ORG,
        name,
        description: "",
        status,
        version: 1,
        created_at: 1,
        updated_at: 1,
    };
}

function stateBody(
    connectionState: string,
    extras: Record<string, unknown> = {},
) {
    return {
        status: 200,
        body: { state: "close", connection_state: connectionState, ...extras },
    };
}

function qrBody(label: string, extras: Record<string, unknown> = {}) {
    return {
        status: 200,
        body: {
            qrcode: { base64: label },
            state: "close",
            connection_state: "awaiting_scan",
            ...extras,
        },
    };
}

type ServeOptions = {
    integrations: IntegrationFixture[];
    agents?: ReturnType<typeof agentFixture>[];
    departments?: ReturnType<typeof departmentFixture>[];
    members?: unknown[];
    membersError?: boolean;
    onState?: (call: Call, count: number) => ReturnType<typeof stateBody>;
    onQr?: (call: Call, count: number) => ReturnType<typeof qrBody>;
    onCreate?: (call: Call, count: number) => ReturnType<typeof apiError>;
};

function serve({
    integrations,
    agents = [agentFixture()],
    departments = [],
    members = [],
    membersError = false,
    onState,
    onQr,
    onCreate,
}: ServeOptions) {
    let stateCount = 0;
    let qrCount = 0;
    let createdCount = 0;
    const server = new FakeServer();
    server
        .respond("GET", "/whatsapp/state", (call) => {
            stateCount += 1;
            return onState ? onState(call, stateCount) : stateBody("disconnected");
        })
        .respond("POST", "/whatsapp/qrcode", (call) => {
            qrCount += 1;
            return onQr ? onQr(call, qrCount) : qrBody(`qr-${qrCount}`);
        })
        .respond("POST", "/whatsapp/disconnect", {
            status: 200,
            body: { connection_state: "disconnected", disconnected: true },
        })
        .respond("POST", `/admin/v1/orgs/${ORG}/integrations`, (call) => {
            createdCount += 1;
            if (onCreate) return onCreate(call, createdCount);
            const body = (call.body ?? {}) as Record<string, unknown>;
            const configuration =
                typeof body["config_json"] === "object" && body["config_json"] !== null
                    ? (body["config_json"] as Record<string, unknown>)
                    : {};
            const agentId =
                typeof body["agent_id"] === "string" ? body["agent_id"] : null;
            const ownerActorId =
                typeof body["owner_actor_id"] === "string"
                    ? body["owner_actor_id"]
                    : null;
            const created: IntegrationFixture = {
                id: createdCount === 1 ? "int_created" : `int_created_${createdCount}`,
                agent_id: agentId,
                owner_actor_id: ownerActorId,
                owner_kind:
                    ownerActorId !== null
                        ? "member"
                        : agentId === null
                          ? "none"
                          : "agent",
                kind: "whatsapp",
                status: "active",
                connection_state: "disconnected",
                version: 1,
                has_secret: true,
                configuration,
            };
            integrations.push(created);
            return { status: 201, body: created };
        })
        .respond("DELETE", `/admin/v1/orgs/${ORG}/integrations/`, (call) => {
            const id = decodeURIComponent(call.url.split("/").pop() ?? "");
            const index = integrations.findIndex((item) => item.id === id);
            if (index >= 0) integrations.splice(index, 1);
            return { status: 200, body: { deleted: true } };
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/integrations?limit=`, {
            status: 200,
            body: { items: integrations, next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/integrations/`, (call) => {
            const id = decodeURIComponent(
                call.url
                    .slice(call.url.indexOf("/integrations/") + "/integrations/".length)
                    .split("?")[0] ?? "",
            );
            const found = integrations.find((item) => item.id === id);
            return found === undefined
                ? apiError(404, "not_found", "integration not found")
                : { status: 200, body: found };
        })
        .respond("POST", `/agents/${AGENT}/test-chat/conv_simulation/messages`, {
            status: 200,
            stream: 'event: fim\ndata: {"text":"Simulation reply"}\n\n',
        })
        .respond("POST", `/agents/${AGENT}/test-chat`, {
            status: 200,
            body: { id: "conv_simulation" },
        })
        .respond("GET", `/agents/${AGENT}/test-chat`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
            status: 200,
            body: { items: agents, next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
            status: 200,
            body: { items: departments },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/members`, () =>
            membersError
                ? apiError(500, "internal_error", "members unavailable")
                : {
                      status: 200,
                      body: { items: members, next_cursor: null },
                  },
        )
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
    return server;
}

function Where() {
    const location = useLocation();
    return <output data-testid="where">{`${location.pathname}${location.search}`}</output>;
}

function mountAt(
    search: string,
    options: { strict?: boolean; registry?: ExtensionRegistry } = {},
) {
    const routes = (
        <>
            <Routes>
                <Route
                    path="/orgs/:orgId/channels/whatsapp/connect"
                    element={<ConnectWhatsapp />}
                />
                <Route path="/orgs/:orgId/channels" element={<div />} />
                <Route path="/orgs/:orgId/inbox" element={<div />} />
                <Route path="/orgs/:orgId/users" element={<div />} />
            </Routes>
            <Where />
        </>
    );
    const tree = (
        <MemoryRouter
            initialEntries={[`/orgs/${ORG}/channels/whatsapp/connect${search}`]}
        >
            <ConsoleModeProvider>
                {options.registry !== undefined ? (
                    <ExtensionProvider registry={options.registry} humanSession>
                        {routes}
                    </ExtensionProvider>
                ) : (
                    routes
                )}
            </ConsoleModeProvider>
        </MemoryRouter>
    );
    render(options.strict ? <StrictMode>{tree}</StrictMode> : tree);
}

function mount(step = 2) {
    mountAt(`?passo=${step}&agente=${AGENT}`);
}

async function flushPromises() {
    await act(async () => {
        await vi.advanceTimersByTimeAsync(0);
    });
}

beforeEach(() => {
    clearPeopleCache();
});

afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    invalidateHomeData();
    clearPeopleCache();
    access.canWrite = true;
});

describe("ConnectWhatsapp QR lifecycle", () => {
    it("does not trust a stale stored connected state", async () => {
        const server = serve({
            integrations: [integrationFixture("int_stale", "connected")],
            onState: () => stateBody("disconnected"),
        });
        mountAt("?integration=int_stale&passo=2");

        const image = await screen.findByRole("img", { name: "Scan the QR code with your phone" });
        expect(image.getAttribute("src")).toContain("qr-1");
        expect(screen.getByTestId("where").textContent).toContain("passo=2");
        expect(screen.queryByText("Send a real test message")).toBeNull();
        expect(server.callsFor("GET", "/whatsapp/state").length).toBeGreaterThanOrEqual(1);
        expect(server.callsFor("GET", "/whatsapp/state")[0]?.url).toContain("int_stale");
        expect(server.callsFor("POST", "/whatsapp/qrcode").length).toBeGreaterThanOrEqual(1);
        expect(server.callsFor("POST", "/whatsapp/qrcode")[0]?.url).toContain("int_stale");
    });

    it("uses exactly the integration in the URL when the assistant has another connected number", async () => {
        const server = serve({
            integrations: [
                integrationFixture("int_target", "disconnected"),
                integrationFixture("int_connected", "connected"),
            ],
            onState: () => stateBody("disconnected"),
        });
        mountAt("?integration=int_target&passo=2");

        await screen.findByRole("img", { name: "Scan the QR code with your phone" });
        const stateCalls = server.callsFor("GET", "/whatsapp/state");
        expect(stateCalls.length).toBeGreaterThanOrEqual(1);
        expect(stateCalls.every((call) => call.url.includes("int_target"))).toBe(true);
        const qrCalls = server.callsFor("POST", "/whatsapp/qrcode");
        expect(qrCalls.length).toBeGreaterThanOrEqual(1);
        expect(qrCalls.every((call) => call.url.includes("int_target"))).toBe(true);
        expect(
            server.calls.filter(
                (call) =>
                    call.method === "POST" &&
                    call.url === `/admin/v1/orgs/${ORG}/integrations`,
            ),
        ).toHaveLength(0);
    });

    it("does not skip to step 3 when changing device even if the integration is connected", async () => {
        serve({
            integrations: [integrationFixture("int_target", "connected")],
            onState: () => stateBody("connected", { phone: "5521973900086" }),
        });
        mountAt("?integration=int_target&passo=2&trocar=1");

        expect(await screen.findByText("Change this number's device")).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: "Disconnect and generate QR" }),
        ).toBeInTheDocument();
        expect(screen.queryByText("Send a real test message")).toBeNull();
        expect(screen.getByTestId("where").textContent).toContain("passo=2");
    });

    it("reaches step 3 after one failed state poll", async () => {
        let stateCount = 0;
        serve({
            integrations: [integrationFixture("int_poll", "disconnected")],
            onState: () => {
                stateCount += 1;
                if (stateCount === 1) throw new Error("state unavailable");
                return stateBody("connected");
            },
        });
        mountAt("?integration=int_poll&passo=2");

        const heading = await screen.findByText("Send a real test message", {}, {
            timeout: 15_000,
        });
        expect(heading).toBeInTheDocument();
        expect(screen.getByTestId("where").textContent).toContain("passo=3");
    });

    it("rotates the QR code every 20 seconds while waiting", async () => {
        vi.useFakeTimers({ shouldAdvanceTime: true });
        try {
            const server = serve({
                integrations: [integrationFixture("int_rotate", "disconnected")],
                onState: () => stateBody("disconnected"),
            });
            mountAt("?integration=int_rotate&passo=2");

            const image = await screen.findByRole("img", {
                name: "Scan the QR code with your phone",
            });
            expect(image.getAttribute("src")).toContain("qr-1");
            expect(server.callsFor("POST", "/whatsapp/qrcode")).toHaveLength(1);

            await act(async () => {
                await vi.advanceTimersByTimeAsync(20_000);
            });
            await flushPromises();

            expect(server.callsFor("POST", "/whatsapp/qrcode").length).toBeGreaterThanOrEqual(2);
            expect(image.getAttribute("src")).toContain("qr-2");
        } finally {
            vi.useRealTimers();
        }
    });

    it("expires after 3 minutes and restarts only when a new QR is requested", async () => {
        vi.useFakeTimers({ shouldAdvanceTime: true });
        try {
            const server = serve({
                integrations: [integrationFixture("int_expire", "disconnected")],
                onState: () => stateBody("disconnected"),
            });
            mountAt("?integration=int_expire&passo=2");

            await screen.findByRole("img", { name: "Scan the QR code with your phone" });

            await act(async () => {
                await vi.advanceTimersByTimeAsync(180_000);
            });
            await flushPromises();

            expect(screen.getByText("QR expired")).toBeInTheDocument();
            const button = screen.getByRole("button", { name: "Generate new QR" });
            expect(button).toBeInTheDocument();

            const stateCallsAtExpiry = server.callsFor("GET", "/whatsapp/state").length;
            const qrCallsAtExpiry = server.callsFor("POST", "/whatsapp/qrcode").length;
            await act(async () => {
                await vi.advanceTimersByTimeAsync(60_000);
            });
            await flushPromises();
            expect(server.callsFor("GET", "/whatsapp/state")).toHaveLength(stateCallsAtExpiry);
            expect(server.callsFor("POST", "/whatsapp/qrcode")).toHaveLength(qrCallsAtExpiry);

            await act(async () => {
                fireEvent.click(button);
                await vi.advanceTimersByTimeAsync(0);
            });
            await flushPromises();
            expect(server.callsFor("POST", "/whatsapp/qrcode").length).toBeGreaterThan(
                qrCallsAtExpiry,
            );
            expect(
                screen.getByRole("img", { name: "Scan the QR code with your phone" }),
            ).toBeInTheDocument();
        } finally {
            vi.useRealTimers();
        }
    });
});

describe("ConnectWhatsapp real test step (WA-07)", () => {
    const PHONE = "5511999990000";
    const SHOWN_PHONE = "+55 (11) 99999-0000";

    function reachStep3(inbound: string) {
        serve({
            integrations: [integrationFixture("int_real", "connected")],
            onState: () => stateBody("connected", { phone: PHONE, inbound }),
        });
        mountAt("?integration=int_real&passo=2");
    }

    it("leads with the real test to the API phone and labels the simulation", async () => {
        reachStep3("ready");

        await screen.findByText("Send a real test message");
        await waitFor(() =>
            expect(screen.getByText("Send a real test message")).toBeInTheDocument(),
        );
        expect(screen.getAllByText(SHOWN_PHONE).length).toBeGreaterThan(1);
        expect(
            screen.getByText(
                `Take another phone and send a message to the connected number ${SHOWN_PHONE}. If the assistant replies, service is working.`,
            ),
        ).toBeInTheDocument();
        expect(screen.queryByText(/5511999990000/)).toBeNull();
        expect(screen.getByText("The assistant ignores group messages.")).toBeInTheDocument();
        expect(
            screen.getByText("Simulation — not sent to WhatsApp"),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: "Send simulation" }),
        ).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Send test" })).toBeNull();
        expect(
            screen.queryByText("Message receiving is not set up"),
        ).toBeNull();
    });

    it("warns only when inbound is not_configured", async () => {
        reachStep3("not_configured");

        await screen.findByText("Message receiving is not set up");
        await waitFor(() =>
            expect(screen.getByText("Message receiving is not set up")).toBeInTheDocument(),
        );
        expect(
            screen.getByText(/webhook_base_url/),
        ).toBeInTheDocument();
        expect(screen.getByText("The assistant ignores group messages.")).toBeInTheDocument();
    });

    it("renders the simulation as a neutral transcript without WhatsApp bubbles", async () => {
        reachStep3("ready");
        await screen.findByText("Send a real test message");

        const input = screen.getByPlaceholderText("Do you accept Acme Health?");
        fireEvent.change(input, { target: { value: "Hello from simulation" } });
        fireEvent.click(screen.getByRole("button", { name: "Send simulation" }));

        expect(await screen.findByText(/Simulation reply/)).toBeInTheDocument();
        expect(screen.getByText(/Hello from simulation/)).toBeInTheDocument();
        const container = document.body;
        expect(container.querySelector(".poph-ch-wiz__bubble")).toBeNull();
        expect(container.querySelector(".poph-ch-wiz__transcript")).not.toBeNull();
        expect(screen.queryByText("RECEIVED")).toBeNull();
        expect(screen.queryByText("ANSWERED")).toBeNull();
        expect(
            screen.queryByText(/Message received and answered/),
        ).toBeNull();
    });

    it("keeps the pairing code and refreshes it with the QR rotation using the same number", async () => {
        vi.useFakeTimers({ shouldAdvanceTime: true });
        try {
            const server = serve({
                integrations: [integrationFixture("int_pair", "disconnected")],
                onState: () => stateBody("disconnected"),
                onQr: (_call, count) =>
                    qrBody(`qr-${count}`, {
                        pairing_code: `CODE000${count}`,
                    }),
            });
            mountAt("?integration=int_pair&passo=2");

            await screen.findByRole("img", {
                name: "Scan the QR code with your phone",
            });
            const pairingInput = screen.getByPlaceholderText("5511988887777");
            fireEvent.change(pairingInput, { target: { value: PHONE } });
            fireEvent.click(screen.getByRole("button", { name: "Generate code" }));

            expect(await screen.findByText(/CODE0002/)).toBeInTheDocument();
            expect(
                screen.getByRole("button", { name: "Copy code" }),
            ).toBeInTheDocument();
            const qrCallsBefore = server.callsFor("POST", "/whatsapp/qrcode").length;

            await act(async () => {
                await vi.advanceTimersByTimeAsync(20_000);
            });
            await flushPromises();

            const qrCalls = server.callsFor("POST", "/whatsapp/qrcode");
            expect(qrCalls.length).toBeGreaterThan(qrCallsBefore);
            const refreshCall = qrCalls[qrCalls.length - 1];
            expect(refreshCall?.body).toEqual({ number: PHONE });
            expect(screen.getByText(new RegExp(`CODE000${qrCalls.length}`))).toBeInTheDocument();
        } finally {
            vi.useRealTimers();
        }
    });
});

describe("ConnectWhatsapp step 1 phone tag", () => {
    const FORMATTED = "+55 (21) 97390-0086";

    afterEach(() => {
        act(() => setLocale("en-US"));
    });

    function mountStep1(integrations: ReturnType<typeof integrationFixture>[]) {
        serve({ integrations });
        mount(1);
    }

    it("shows the assistant's number formatted", async () => {
        mountStep1([integrationFixture("int_tag", "connected", "5521973900086")]);

        expect(await screen.findByText(`Already uses ${FORMATTED}`)).toBeInTheDocument();
        expect(screen.queryByText(/5521973900086/)).toBeNull();
    });

    it("shows the tag in Brazilian Portuguese", async () => {
        act(() => setLocale("pt-BR"));
        mountStep1([integrationFixture("int_tag_pt", "connected", "5521973900086")]);

        expect(
            await screen.findByText(ptBRWhatsapp.alreadyUses.replace("{phone}", FORMATTED)),
        ).toBeInTheDocument();
    });

    it("prefers the connected channel when the assistant has more than one", async () => {
        mountStep1([
            integrationFixture("int_offline_tag", "disconnected", "552132101234"),
            integrationFixture("int_online_tag", "connected", "5521973900086"),
        ]);

        expect(await screen.findByText(`Already uses ${FORMATTED}`)).toBeInTheDocument();
        expect(screen.queryByText(/3210-1234/)).toBeNull();
    });

    it("shows the connected count and shared-assistant banner for several numbers", async () => {
        mountStep1([
            integrationFixture("int_tag_one", "connected", "5521973900086"),
            integrationFixture("int_tag_two", "connected", "5511999999999"),
        ]);

        expect(
            await screen.findByText(`Already uses ${FORMATTED} and 1 more`),
        ).toBeInTheDocument();
        expect(
            screen.getByText("This assistant will also handle the new number."),
        ).toBeInTheDocument();
        expect(screen.queryByText(/5511999999999/)).toBeNull();
    });

    it("shows the integration's assistant and department for reading only", async () => {
        serve({
            integrations: [
                integrationFixture("int_read", "connected", "5521973900086"),
            ],
        });
        mountAt("?integration=int_read&passo=1");

        await waitFor(() => {
            const locked = document.querySelector(".poph-ch-wiz__locked");
            expect(locked?.textContent).toContain("Example assistant");
        });
        expect(screen.queryByRole("button", { name: /Create new assistant/ })).toBeNull();
        expect(
            document.querySelectorAll(".poph-ch-wiz__agents .poph-ch-wiz__agent"),
        ).toHaveLength(0);
        const next = screen.getByRole("button", { name: "Next: Connect device" });
        expect(next).toBeEnabled();
        fireEvent.click(next);
        await waitFor(() =>
            expect(screen.getByTestId("where").textContent).toContain(
                "integration=int_read",
            ),
        );
        expect(screen.getByTestId("where").textContent).toContain("passo=2");
    });

    it("shows the assistant-less integration and department for reading only", async () => {
        serve({
            integrations: [
                assistantlessIntegration("int_read_less", "connected", {
                    phone: "5521973900086",
                    departmentId: RECEPTION,
                }),
            ],
            departments: [departmentFixture(RECEPTION, "Reception")],
        });
        mountAt("?integration=int_read_less&passo=1");

        await waitFor(() => {
            const locked = document.querySelector(".poph-ch-wiz__locked");
            expect(locked?.textContent).toContain("No assistant");
            expect(locked?.textContent).toContain("Reception");
        });
        expect(screen.queryByRole("combobox")).toBeNull();
    });
});


describe("ConnectWhatsapp without an assistant", () => {
    it("shows No assistant last with the department select and preselects the single active department", async () => {
        serve({
            integrations: [],
            departments: [
                departmentFixture(RECEPTION, "Reception"),
                departmentFixture("dept_archived", "Old department", "archived"),
            ],
        });
        mount(1);

        const assistant = await screen.findByRole("button", { name: /Example assistant/ });
        expect(assistant).toHaveAttribute("aria-pressed", "true");

        const option = screen.getByRole("button", { name: /No assistant/ });
        expect(option).toHaveAttribute("aria-pressed", "false");
        const cards = Array.from(
            document.querySelectorAll(".poph-ch-wiz__agents .poph-ch-wiz__agent"),
        );
        expect(cards[cards.length - 1]).toBe(option);
        expect(option.querySelector(".sofa-avatar")).toBeNull();
        expect(option.querySelector(".poph-ch-wiz__agent-icon")).not.toBeNull();

        fireEvent.click(option);
        expect(option).toHaveAttribute("aria-pressed", "true");

        const select = await screen.findByRole("combobox", {
            name: "Department that receives the conversations",
        });
        await waitFor(() => expect(select).toHaveValue(RECEPTION));
        expect(
            within(select)
                .getAllByRole("option")
                .map((item) => item.textContent),
        ).toEqual(["—", "Reception"]);
        expect(screen.getByRole("button", { name: "Next: Connect device" })).toBeEnabled();
    });

    it("keeps Next disabled until a department is chosen when two are active", async () => {
        serve({
            integrations: [],
            departments: [
                departmentFixture(RECEPTION, "Reception"),
                departmentFixture(BILLING, "Billing"),
            ],
        });
        mount(1);

        fireEvent.click(await screen.findByRole("button", { name: /No assistant/ }));
        const select = await screen.findByRole("combobox", {
            name: "Department that receives the conversations",
        });
        await waitFor(() => expect(select).toHaveValue(""));
        const next = screen.getByRole("button", { name: "Next: Connect device" });
        expect(next).toBeDisabled();
        expect(screen.getByText("Choose the department to continue.")).toBeInTheDocument();

        fireEvent.change(select, { target: { value: BILLING } });
        expect(select).toHaveValue(BILLING);
        expect(next).toBeEnabled();
        expect(screen.queryByText("Choose the department to continue.")).toBeNull();
    });

    it("creates the channel through the org route and uses org QR, pairing and state routes", async () => {
        const server = serve({
            integrations: [],
            departments: [departmentFixture(RECEPTION, "Reception")],
        });
        mount(1);

        fireEvent.click(await screen.findByRole("button", { name: /No assistant/ }));
        const select = await screen.findByRole("combobox", {
            name: "Department that receives the conversations",
        });
        await waitFor(() => expect(select).toHaveValue(RECEPTION));
        fireEvent.click(screen.getByRole("button", { name: "Next: Connect device" }));

        const createCalls = () =>
            server.calls.filter(
                (call) =>
                    call.method === "POST" &&
                    call.url === `/admin/v1/orgs/${ORG}/integrations`,
            );
        await waitFor(() => expect(createCalls()).toHaveLength(1));
        const createCall = createCalls()[0];
        expect(createCall?.url).toBe(`/admin/v1/orgs/${ORG}/integrations`);
        expect(createCall?.body).toEqual({
            kind: "whatsapp",
            status: "active",
            agent_id: null,
            config_json: { department_id: RECEPTION },
        });
        await waitFor(() => {
            const where = screen.getByTestId("where").textContent ?? "";
            expect(where).toContain("agente=none");
            expect(where).toContain(`department=${RECEPTION}`);
            expect(where).toContain("integration=int_created");
            expect(where).toContain("passo=2");
        });

        await screen.findByRole("img", { name: "Scan the QR code with your phone" });
        const qrCallsAfterCreate = server.callsFor("POST", "/whatsapp/qrcode");
        expect(qrCallsAfterCreate.length).toBeGreaterThanOrEqual(1);
        expect(
            qrCallsAfterCreate.every(
                (call) =>
                    call.url ===
                    `/admin/v1/orgs/${ORG}/integrations/int_created/whatsapp/qrcode`,
            ),
        ).toBe(true);

        const pairingInput = screen.getByPlaceholderText("5511988887777");
        fireEvent.change(pairingInput, { target: { value: "5511999990000" } });
        fireEvent.click(screen.getByRole("button", { name: "Generate code" }));
        await waitFor(() => {
            const calls = server.callsFor("POST", "/whatsapp/qrcode");
            expect(
                calls.some(
                    (call) =>
                        (call.body as { number?: string } | undefined)?.number ===
                        "5511999990000",
                ),
            ).toBe(true);
        });

        fireEvent.click(screen.getByRole("button", { name: "Check connection" }));
        await waitFor(() =>
            expect(
                server.callsFor(
                    "GET",
                    `/admin/v1/orgs/${ORG}/integrations/int_created/whatsapp/state`,
                ).length,
            ).toBeGreaterThanOrEqual(1),
        );
        const whatsappCalls = server.calls.filter((call) =>
            call.url.includes("/whatsapp/"),
        );
        expect(whatsappCalls.length).toBeGreaterThanOrEqual(3);
        expect(
            whatsappCalls
                .map((call) => call.url)
                .filter(
                    (url) =>
                        !url.startsWith(
                            `/admin/v1/orgs/${ORG}/integrations/int_created/whatsapp/`,
                        ),
                ),
        ).toEqual([]);
    });

    it("changes the device of an assistant-less channel through the org routes", async () => {
        const server = serve({
            integrations: [
                assistantlessIntegration("int_less", "connected", {
                    phone: "5521973900086",
                    departmentId: RECEPTION,
                    version: 4,
                }),
            ],
            departments: [departmentFixture(RECEPTION, "Reception")],
            onState: () => stateBody("connected", { phone: "5521973900086" }),
        });
        mountAt(`?agente=none&integration=int_less&passo=2&trocar=1`);

        fireEvent.click(
            await screen.findByRole("button", { name: "Disconnect and generate QR" }),
        );
        await waitFor(() =>
            expect(
                server.callsFor(
                    "POST",
                    `/admin/v1/orgs/${ORG}/integrations/int_less/whatsapp/disconnect`,
                ),
            ).toHaveLength(1),
        );
        const disconnectCall = server.callsFor(
            "POST",
            `/admin/v1/orgs/${ORG}/integrations/int_less/whatsapp/disconnect`,
        )[0];
        expect(disconnectCall?.headers["if-match"]).toBe("4");
        await waitFor(() =>
            expect(
                server.callsFor(
                    "POST",
                    `/admin/v1/orgs/${ORG}/integrations/int_less/whatsapp/qrcode`,
                ).length,
            ).toBeGreaterThanOrEqual(1),
        );
        const whatsappCalls = server.calls.filter((call) =>
            call.url.includes("/whatsapp/"),
        );
        expect(whatsappCalls.length).toBeGreaterThanOrEqual(3);
        expect(
            whatsappCalls
                .map((call) => call.url)
                .filter(
                    (url) =>
                        !url.startsWith(
                            `/admin/v1/orgs/${ORG}/integrations/int_less/whatsapp/`,
                        ),
                ),
        ).toEqual([]);
    });

    it("resumes an assistant-less channel from the URL without creating another integration", async () => {
        const server = serve({
            integrations: [
                assistantlessIntegration("int_resume", "disconnected", {
                    departmentId: RECEPTION,
                }),
            ],
            departments: [departmentFixture(RECEPTION, "Reception")],
            onState: () => stateBody("disconnected"),
        });
        mountAt(`?agente=none&integration=int_resume&passo=2`);

        await screen.findByRole("img", { name: "Scan the QR code with your phone" });
        expect(
            server.calls.filter(
                (call) =>
                    call.method === "POST" &&
                    call.url === `/admin/v1/orgs/${ORG}/integrations`,
            ),
        ).toHaveLength(0);
        const qrCalls = server.callsFor("POST", "/whatsapp/qrcode");
        expect(qrCalls.length).toBeGreaterThanOrEqual(1);
        expect(
            qrCalls.every(
                (call) =>
                    call.url ===
                    `/admin/v1/orgs/${ORG}/integrations/int_resume/whatsapp/qrcode`,
            ),
        ).toBe(true);
        expect(screen.getByTestId("where").textContent).toContain("passo=2");
    });

    it("creates once when reloaded at step 2 with the department in the URL", async () => {
        const server = serve({
            integrations: [],
            departments: [
                departmentFixture(RECEPTION, "Reception"),
                departmentFixture(BILLING, "Billing"),
            ],
        });
        mountAt(`?agente=none&department=${BILLING}&passo=2`);

        const createCalls = () =>
            server.calls.filter(
                (call) =>
                    call.method === "POST" &&
                    call.url === `/admin/v1/orgs/${ORG}/integrations`,
            );
        await waitFor(() => expect(createCalls()).toHaveLength(1));
        expect(createCalls()[0]?.body).toEqual({
            kind: "whatsapp",
            status: "active",
            agent_id: null,
            config_json: { department_id: BILLING },
        });
        await screen.findByRole("img", { name: "Scan the QR code with your phone" });
        expect(createCalls()).toHaveLength(1);
    });

    it("resumes the no-assistant step with the department from the URL", async () => {
        serve({
            integrations: [],
            departments: [
                departmentFixture(RECEPTION, "Reception"),
                departmentFixture(BILLING, "Billing"),
            ],
        });
        mountAt(`?agente=none&department=${BILLING}&passo=1`);

        const select = await screen.findByRole("combobox", {
            name: "Department that receives the conversations",
        });
        await waitFor(() => expect(select).toHaveValue(BILLING));
        expect(screen.getByRole("button", { name: /No assistant/ })).toHaveAttribute(
            "aria-pressed",
            "true",
        );
        expect(screen.getByRole("button", { name: "Next: Connect device" })).toBeEnabled();
    });

    it("shows the assistant-less test step without simulation and opens the department inbox", async () => {
        serve({
            integrations: [
                assistantlessIntegration("int_done", "connected", {
                    phone: "5511999990000",
                    departmentId: RECEPTION,
                }),
            ],
            departments: [departmentFixture(RECEPTION, "Reception")],
            onState: () =>
                stateBody("connected", {
                    phone: "5511999990000",
                    inbound: "ready",
                }),
        });
        mountAt(`?agente=none&integration=int_done&passo=3`);

        expect(await screen.findByText("Send a real test message")).toBeInTheDocument();
        expect(
            screen.getByText(
                "The device is connected without an assistant: messages go to the Reception queue.",
            ),
        ).toBeInTheDocument();
        expect(
            screen.getByText(
                "Use another phone and send a message to +55 (11) 99999-0000. It shows up in Conversations, in the Reception queue, with no automatic reply.",
            ),
        ).toBeInTheDocument();
        expect(screen.queryByText("Simulation — not sent to WhatsApp")).toBeNull();
        expect(screen.queryByRole("button", { name: "Send simulation" })).toBeNull();
        expect(screen.queryByText("The assistant ignores group messages.")).toBeNull();

        const assistantRow = screen
            .getByText("Assistant")
            .closest(".poph-ch-wiz__summary-row");
        expect(assistantRow?.textContent).toContain("None");
        const situationRow = screen
            .getByText("Status")
            .closest(".poph-ch-wiz__summary-row");
        expect(situationRow?.textContent).toContain(
            "Receiving messages · no automatic reply",
        );
        const departmentRow = screen
            .getByText("Department that receives the conversations")
            .closest(".poph-ch-wiz__summary-row");
        expect(departmentRow?.textContent).toContain("Reception");

        fireEvent.click(screen.getByRole("button", { name: "Open Conversations" }));
        expect((await screen.findByTestId("where")).textContent).toBe(
            `/orgs/${ORG}/inbox?department=${RECEPTION}`,
        );
    });

    it("keeps the inbound warning on the assistant-less test step", async () => {
        serve({
            integrations: [
                assistantlessIntegration("int_inbound", "connected", {
                    phone: "5511999990000",
                    departmentId: RECEPTION,
                }),
            ],
            departments: [departmentFixture(RECEPTION, "Reception")],
            onState: () =>
                stateBody("connected", {
                    phone: "5511999990000",
                    inbound: "not_configured",
                }),
        });
        mountAt(`?agente=none&integration=int_inbound&passo=3`);

        expect(
            await screen.findByText("Message receiving is not set up"),
        ).toBeInTheDocument();
        expect(screen.getByText(/webhook_base_url/)).toBeInTheDocument();
        expect(
            screen.getByText(
                "Use another phone and send a message to +55 (11) 99999-0000. It shows up in Conversations, in the Reception queue, with no automatic reply.",
            ),
        ).toBeInTheDocument();
    });

    it("offers Connect without an assistant when the org has no active assistants", async () => {
        const server = serve({
            integrations: [],
            agents: [],
            departments: [departmentFixture(RECEPTION, "Reception")],
        });
        mountAt("?passo=1");

        expect(await screen.findByText("No active assistant")).toBeInTheDocument();
        fireEvent.click(
            screen.getByRole("button", { name: "Connect without an assistant" }),
        );
        const select = await screen.findByRole("combobox", {
            name: "Department that receives the conversations",
        });
        await waitFor(() => expect(select).toHaveValue(RECEPTION));
        expect(screen.getByRole("button", { name: /No assistant/ })).toHaveAttribute(
            "aria-pressed",
            "true",
        );
        expect(screen.getByTestId("where").textContent).toContain("agente=none");
        expect(
            server.callsFor("POST", `/admin/v1/orgs/${ORG}/integrations`),
        ).toHaveLength(0);
    });

    it("shows a department_required API error as the step error", async () => {
        const server = serve({
            integrations: [],
            departments: [
                departmentFixture(RECEPTION, "Reception"),
                departmentFixture(BILLING, "Billing"),
            ],
            onCreate: () =>
                apiError(
                    422,
                    "department_required",
                    "a channel without an assistant needs a department when the organization has active departments",
                ),
        });
        mountAt(`?agente=none&passo=2`);

        expect(
            await screen.findByText("Choose the department to continue."),
        ).toBeInTheDocument();
        expect(
            screen.getByText("I couldn't prepare the connection"),
        ).toBeInTheDocument();
        const createCalls = server.calls.filter(
            (call) =>
                call.method === "POST" &&
                call.url === `/admin/v1/orgs/${ORG}/integrations`,
        );
        expect(createCalls).toHaveLength(1);
        expect(createCalls[0]?.body).toEqual({
            kind: "whatsapp",
            status: "active",
            agent_id: null,
            config_json: {},
        });
    });
});

describe("ConnectWhatsapp new number flow", () => {
    function createCalls(server: FakeServer) {
        return server.calls.filter(
            (call) =>
                call.method === "POST" &&
                call.url === `/admin/v1/orgs/${ORG}/integrations`,
        );
    }

    it("creates a fresh integration and its own QR when the assistant already has a connected number", async () => {
        const server = serve({
            integrations: [
                integrationFixture("int_existing", "connected", "5521973900086"),
            ],
        });
        mountAt(`?novo=1&agente=${AGENT}`);

        expect(
            await screen.findByText("Already uses +55 (21) 97390-0086"),
        ).toBeInTheDocument();
        expect(
            screen.getByText("This assistant will also handle the new number."),
        ).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: "Next: Connect device" }));

        await waitFor(() => expect(createCalls(server)).toHaveLength(1));
        expect(createCalls(server)[0]?.body).toEqual({
            kind: "whatsapp",
            status: "active",
            agent_id: AGENT,
        });
        await screen.findByRole("img", { name: "Scan the QR code with your phone" });

        await waitFor(() => {
            const where = screen.getByTestId("where").textContent ?? "";
            expect(where).toContain("integration=int_created");
            expect(where).toContain("passo=2");
            expect(where).not.toContain("passo=3");
        });
        const qrCalls = server.callsFor("POST", "/whatsapp/qrcode");
        expect(qrCalls.length).toBeGreaterThanOrEqual(1);
        expect(
            qrCalls.every(
                (call) =>
                    call.url ===
                    `/admin/v1/orgs/${ORG}/integrations/int_created/whatsapp/qrcode`,
            ),
        ).toBe(true);
        expect(
            server
                .callsFor("GET", "/whatsapp/state")
                .every((call) => call.url.includes("int_created")),
        ).toBe(true);
        expect(screen.queryByText("Send a real test message")).toBeNull();
        expect(screen.getByText(/Waiting for scan/)).toBeInTheDocument();
    });

    it("creates only once under StrictMode and resumes from the integration URL", async () => {
        const server = serve({
            integrations: [
                integrationFixture("int_existing", "connected", "5521973900086"),
            ],
        });
        mountAt(`?agente=${AGENT}&passo=2`, { strict: true });

        await waitFor(() => expect(createCalls(server)).toHaveLength(1));
        await screen.findByRole("img", { name: "Scan the QR code with your phone" });
        expect(createCalls(server)).toHaveLength(1);
        let search = "";
        await waitFor(() => {
            const where = screen.getByTestId("where").textContent ?? "";
            search = where.slice(where.indexOf("?"));
            expect(search).toContain("integration=int_created");
        });

        cleanup();
        mountAt(search);
        await screen.findByRole("img", { name: "Scan the QR code with your phone" });
        expect(createCalls(server)).toHaveLength(1);
        const qrCalls = server.callsFor("POST", "/whatsapp/qrcode");
        expect(qrCalls.length).toBeGreaterThanOrEqual(1);
        expect(
            qrCalls.every((call) => call.url.includes("/integrations/int_created/")),
        ).toBe(true);
        expect(
            server
                .callsFor("GET", "/whatsapp/state")
                .every((call) => call.url.includes("int_created")),
        ).toBe(true);
    });

    it("shows the discard confirmation from the header back and deletes the new integration", async () => {
        const server = serve({ integrations: [] });
        mountAt(`?agente=${AGENT}&passo=2`);
        await screen.findByRole("img", { name: "Scan the QR code with your phone" });

        fireEvent.click(screen.getByRole("button", { name: "Back to Channels" }));
        const dialog = await screen.findByRole("dialog", {
            name: "Discard this connection?",
        });
        expect(
            within(dialog).getByText(
                "The number was not connected yet. The connection will be deleted.",
            ),
        ).toBeInTheDocument();
        expect(
            server.callsFor("DELETE", `/admin/v1/orgs/${ORG}/integrations/int_created`),
        ).toHaveLength(0);
        fireEvent.click(within(dialog).getByRole("button", { name: "Discard" }));

        await waitFor(() =>
            expect(
                server.callsFor(
                    "DELETE",
                    `/admin/v1/orgs/${ORG}/integrations/int_created`,
                ),
            ).toHaveLength(1),
        );
        await waitFor(() =>
            expect(screen.getByTestId("where").textContent).toBe(
                `/orgs/${ORG}/channels`,
            ),
        );
    });

    it("cancels the discard from step 2 back and then deletes when confirmed", async () => {
        const server = serve({ integrations: [] });
        mountAt(`?agente=${AGENT}&passo=2`);
        await screen.findByRole("img", { name: "Scan the QR code with your phone" });

        fireEvent.click(screen.getByRole("button", { name: "Back" }));
        const dialog = await screen.findByRole("dialog", {
            name: "Discard this connection?",
        });
        fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
        await waitFor(() =>
            expect(screen.queryByRole("dialog", { name: "Discard this connection?" })).toBeNull(),
        );
        expect(
            server.callsFor("DELETE", `/admin/v1/orgs/${ORG}/integrations/int_created`),
        ).toHaveLength(0);
        expect(screen.getByTestId("where").textContent).toContain("passo=2");

        fireEvent.click(screen.getByRole("button", { name: "Back" }));
        const again = await screen.findByRole("dialog", {
            name: "Discard this connection?",
        });
        fireEvent.click(within(again).getByRole("button", { name: "Discard" }));
        await waitFor(() =>
            expect(
                server.callsFor(
                    "DELETE",
                    `/admin/v1/orgs/${ORG}/integrations/int_created`,
                ),
            ).toHaveLength(1),
        );
        await waitFor(() =>
            expect(screen.getByTestId("where").textContent).toBe(
                `/orgs/${ORG}/channels`,
            ),
        );
    });

    it("never deletes a connected integration through cancel or back", async () => {
        const server = serve({
            integrations: [
                integrationFixture("int_conn", "connected", "5521973900086"),
            ],
            onState: () => stateBody("connected", { phone: "5521973900086" }),
        });
        mountAt("?integration=int_conn&passo=1");

        fireEvent.click(await screen.findByRole("button", { name: "Cancel" }));
        await waitFor(() =>
            expect(screen.getByTestId("where").textContent).toBe(
                `/orgs/${ORG}/channels`,
            ),
        );
        expect(
            server.calls.filter((call) => call.method === "DELETE"),
        ).toHaveLength(0);
        expect(screen.queryByRole("dialog")).toBeNull();
    });

    it("never deletes a connected integration from the header back on step 3", async () => {
        const server = serve({
            integrations: [
                integrationFixture("int_conn", "connected", "5521973900086"),
            ],
            onState: () => stateBody("connected", { phone: "5521973900086" }),
        });
        mountAt("?integration=int_conn&passo=2");
        await screen.findByText("Send a real test message");

        fireEvent.click(screen.getByRole("button", { name: "Back to Channels" }));
        await waitFor(() =>
            expect(screen.getByTestId("where").textContent).toBe(
                `/orgs/${ORG}/channels`,
            ),
        );
        expect(
            server.calls.filter((call) => call.method === "DELETE"),
        ).toHaveLength(0);
        expect(screen.queryByRole("dialog")).toBeNull();
    });
});

describe("ConnectWhatsapp duplicate number", () => {
    afterEach(() => {
        act(() => setLocale("en-US"));
    });

    it("shows the danger alert, stops polling, hides the QR and deletes the new integration", async () => {
        vi.useFakeTimers({ shouldAdvanceTime: true });
        try {
            const server = serve({
                integrations: [
                    integrationFixture("int_holder", "connected", "+55 (21) 97390-0086"),
                ],
                onState: () =>
                    stateBody("connected", {
                        phone: "5521973900086",
                        inbound: "ready",
                    }),
            });
            mountAt(`?agente=${AGENT}&passo=2`);
            await screen.findByRole("img", {
                name: "Scan the QR code with your phone",
            });

            await act(async () => {
                await vi.advanceTimersByTimeAsync(4_000);
            });
            await flushPromises();

            const alert = await screen.findByRole("alert", {
                name: "This number is already in use",
            });
            expect(
                within(alert).getByText(
                    "+55 (21) 97390-0086 is already connected to Example assistant. Each number can have only one assistant.",
                ),
            ).toBeInTheDocument();
            expect(
                screen.queryByRole("img", { name: "Scan the QR code with your phone" }),
            ).toBeNull();
            expect(screen.getByText("Go to Channels")).toBeInTheDocument();

            const stateCalls = server.callsFor("GET", "/whatsapp/state").length;
            await act(async () => {
                await vi.advanceTimersByTimeAsync(8_000);
            });
            await flushPromises();
            expect(server.callsFor("GET", "/whatsapp/state")).toHaveLength(stateCalls);

            fireEvent.click(
                screen.getByRole("button", { name: "Disconnect this number" }),
            );
            await waitFor(() =>
                expect(
                    server.callsFor(
                        "DELETE",
                        `/admin/v1/orgs/${ORG}/integrations/int_created`,
                    ),
                ).toHaveLength(1),
            );
            await waitFor(() =>
                expect(screen.getByTestId("where").textContent).toBe(
                    `/orgs/${ORG}/channels`,
                ),
            );
            expect(server.callsFor("POST", "/whatsapp/disconnect")).toHaveLength(0);
        } finally {
            vi.useRealTimers();
        }
    });

    it("disconnects a pre-existing integration through the WhatsApp route and names a no-assistant holder in Portuguese", async () => {
        act(() => setLocale("pt-BR"));
        const server = serve({
            integrations: [
                channelIntegration("int_holder", null, "connected", {
                    phone: "+55 (21) 97390-0086",
                    departmentId: RECEPTION,
                }),
                channelIntegration("int_dup", AGENT, "disconnected", { version: 5 }),
            ],
            departments: [departmentFixture(RECEPTION, "Reception")],
            onState: () => stateBody("connected", { phone: "5521973900086" }),
        });
        mountAt("?integration=int_dup&passo=2");

        const alert = await screen.findByRole("alert", {
            name: ptBRWhatsapp.numberInUseTitle,
        });
        expect(
            within(alert).getByText(
                ptBRWhatsapp.numberInUseSameOrg
                    .replace("{phone}", "+55 (21) 97390-0086")
                    .replace("{channel}", ptBRChannels.noAssistant),
            ),
        ).toBeInTheDocument();
        expect(
            within(alert).getByRole("button", {
                name: ptBRWhatsapp.numberInUseGoToChannels,
            }),
        ).toBeInTheDocument();
        expect(screen.queryByRole("img")).toBeNull();

        fireEvent.click(
            screen.getByRole("button", { name: ptBRWhatsapp.numberInUseDisconnect }),
        );
        await waitFor(() =>
            expect(
                server.callsFor(
                    "POST",
                    `/admin/v1/orgs/${ORG}/integrations/int_dup/whatsapp/disconnect`,
                ),
            ).toHaveLength(1),
        );
        const disconnect = server.callsFor(
            "POST",
            `/admin/v1/orgs/${ORG}/integrations/int_dup/whatsapp/disconnect`,
        )[0];
        expect(disconnect?.headers["if-match"]).toBe("5");
        expect(
            server.calls.filter((call) => call.method === "DELETE"),
        ).toHaveLength(0);
        await waitFor(() =>
            expect(screen.getByTestId("where").textContent).toBe(
                `/orgs/${ORG}/channels`,
            ),
        );
    });

    it("does not warn when the other connected channel has another number", async () => {
        serve({
            integrations: [
                integrationFixture("int_holder", "connected", "5521973900086"),
                channelIntegration("int_mine", AGENT, "disconnected"),
            ],
            onState: () => stateBody("connected", { phone: "5511999990000" }),
        });
        mountAt("?integration=int_mine&passo=2");

        expect(
            await screen.findByText("Send a real test message"),
        ).toBeInTheDocument();
        expect(screen.queryByRole("alert")).toBeNull();
    });

    it("does not warn when the channel with the same number is disconnected", async () => {
        serve({
            integrations: [
                integrationFixture("int_holder", "disconnected", "5521973900086"),
                channelIntegration("int_mine", AGENT, "disconnected"),
            ],
            onState: () => stateBody("connected", { phone: "5521973900086" }),
        });
        mountAt("?integration=int_mine&passo=2");

        expect(
            await screen.findByText("Send a real test message"),
        ).toBeInTheDocument();
        expect(screen.queryByRole("alert")).toBeNull();
    });
});

describe("ConnectWhatsapp team members", () => {
    afterEach(() => {
        act(() => setLocale("en-US"));
    });

    const ALICE = { actorId: "user:alice", name: "Alice Souza" };
    const BRUNO = { actorId: "user:bruno", name: "Bruno Lima" };

    it("lists assistants, then team members, then No assistant", async () => {
        serve({
            integrations: [],
            members: [memberGroup([ALICE, BRUNO])],
        });
        mountAt("?passo=1");

        const group = await screen.findByRole("group", { name: "Team members" });
        expect(within(group).getByText("Team members")).toBeInTheDocument();
        const cards = Array.from(
            document.querySelectorAll(".poph-ch-wiz__agents .poph-ch-wiz__agent"),
        );
        const labels = cards.map((card) => card.textContent ?? "");
        expect(labels[0]).toContain("Example assistant");
        expect(labels[labels.length - 3]).toContain("Alice Souza");
        expect(labels[labels.length - 2]).toContain("Bruno Lima");
        expect(labels[labels.length - 1]).toContain("No assistant");

        const alice = within(group).getByRole("button", { name: /Alice Souza/ });
        const avatar = alice.querySelector(".sofa-avatar");
        expect(avatar).not.toBeNull();
        expect(avatar?.getAttribute("style") ?? "").toContain("--pop-identity-members");
        expect(within(group).queryAllByText(/@/)).toHaveLength(0);
        expect(within(group).queryByRole("searchbox")).toBeNull();
    });

    it("shows email only when the people source provides it", async () => {
        const registry = createExtensionRegistry()
            .peopleSource({
                id: "proof-people",
                load: async () => [
                    { actorId: "user:ana", name: "Ana Souza", email: "ana@example.test" },
                    { actorId: "user:bruno", name: "Bruno Lima" },
                ],
            })
            .build();
        serve({ integrations: [] });
        mountAt("?passo=1", { registry });

        const group = await screen.findByRole("group", { name: "Team members" });
        const ana = within(group).getByRole("button", { name: /Ana Souza/ });
        expect(within(ana).getByText("ana@example.test")).toBeInTheDocument();
        const bruno = within(group).getByRole("button", { name: /Bruno Lima/ });
        expect(bruno.textContent).not.toContain("@");
        expect(within(group).getAllByText(/@/)).toHaveLength(1);
    });

    it("hides the group when there are no people", async () => {
        serve({ integrations: [], members: [] });
        mountAt("?passo=1");

        expect(
            await screen.findByRole("button", { name: /Example assistant/ }),
        ).toBeInTheDocument();
        expect(screen.queryByRole("group", { name: "Team members" })).toBeNull();
        expect(screen.queryByText("Team members")).toBeNull();
    });

    it("hides the group when the people source fails", async () => {
        serve({ integrations: [], membersError: true });
        mountAt("?passo=1");

        expect(
            await screen.findByRole("button", { name: /Example assistant/ }),
        ).toBeInTheDocument();
        await waitFor(() =>
            expect(screen.queryByRole("group", { name: "Team members" })).toBeNull(),
        );
        expect(screen.queryByText("Team members")).toBeNull();
    });

    it("searches by name and email when there are more than six people", async () => {
        const registry = createExtensionRegistry()
            .peopleSource({
                id: "proof-many-people",
                load: async () => [
                    { actorId: "user:ana", name: "Ana Souza", email: "ana@example.test" },
                    { actorId: "user:bruno", name: "Bruno Lima" },
                    { actorId: "user:carla", name: "Carla Dias" },
                    { actorId: "user:diego", name: "Diego Alves" },
                    {
                        actorId: "user:erica",
                        name: "\u00c9rica Nunes",
                        email: "erica@clinica.example",
                    },
                    { actorId: "user:fabio", name: "F\u00e1bio Rocha" },
                    { actorId: "user:gabriela", name: "Gabriela Pinto" },
                ],
            })
            .build();
        serve({ integrations: [] });
        mountAt("?passo=1", { registry });

        const group = await screen.findByRole("group", { name: "Team members" });
        const search = screen.getByRole("searchbox", {
            name: "Search by name or email",
        });
        expect(within(group).getAllByRole("button")).toHaveLength(7);

        fireEvent.change(search, { target: { value: "fabio" } });
        expect(
            within(group).getByRole("button", { name: /\u00e1bio Rocha/ }),
        ).toBeInTheDocument();
        expect(within(group).queryByRole("button", { name: /Ana Souza/ })).toBeNull();

        fireEvent.change(search, { target: { value: "ERICA@clinica.example" } });
        expect(
            within(group).getByRole("button", { name: /\u00c9rica Nunes/ }),
        ).toBeInTheDocument();
        expect(within(group).queryByRole("button", { name: /\u00e1bio Rocha/ })).toBeNull();

        fireEvent.change(search, { target: { value: "unknown-term" } });
        expect(group.querySelectorAll(".poph-ch-wiz__agent")).toHaveLength(0);
        expect(within(group).getByText("No person found.")).toBeInTheDocument();

        cleanup();
        mountAt("?passo=1", { registry });
        const again = await screen.findByRole("group", { name: "Team members" });
        const freshSearch = screen.getByRole("searchbox", {
            name: "Search by name or email",
        });
        expect(freshSearch).toHaveValue("");
        expect(again.querySelectorAll(".poph-ch-wiz__agent")).toHaveLength(7);
    });

    it("does not show the search with six people", async () => {
        serve({
            integrations: [],
            members: [
                memberGroup([
                    { actorId: "user:p1", name: "Person One" },
                    { actorId: "user:p2", name: "Person Two" },
                    { actorId: "user:p3", name: "Person Three" },
                    { actorId: "user:p4", name: "Person Four" },
                    { actorId: "user:p5", name: "Person Five" },
                    { actorId: "user:p6", name: "Person Six" },
                ]),
            ],
        });
        mountAt("?passo=1");

        await screen.findByRole("group", { name: "Team members" });
        expect(screen.queryByRole("searchbox")).toBeNull();
    });

    it("selects a member, shows the summary, hides the department and writes owner= in the URL", async () => {
        serve({
            integrations: [],
            members: [memberGroup([ALICE, BRUNO])],
            departments: [departmentFixture(RECEPTION, "Reception")],
        });
        mountAt("?passo=1");

        const alice = await screen.findByRole("button", { name: /Alice Souza/ });
        fireEvent.click(alice);
        expect(alice).toHaveAttribute("aria-pressed", "true");
        expect(
            screen.getByText(
                "Conversations go to Alice Souza's Comigo, with no automatic reply.",
            ),
        ).toBeInTheDocument();
        expect(screen.queryByRole("combobox")).toBeNull();
        expect(screen.getByRole("button", { name: "Next: Connect device" })).toBeEnabled();
        await waitFor(() => {
            const where = screen.getByTestId("where").textContent ?? "";
            expect(queryParam(where, "owner")).toBe("user:alice");
            expect(queryParam(where, "agente")).toBeNull();
        });

        const assistant = screen.getByRole("button", { name: /Example assistant/ });
        fireEvent.click(assistant);
        expect(assistant).toHaveAttribute("aria-pressed", "true");
        expect(alice).toHaveAttribute("aria-pressed", "false");
        await waitFor(() => {
            const where = screen.getByTestId("where").textContent ?? "";
            expect(queryParam(where, "owner")).toBeNull();
            expect(queryParam(where, "agente")).toBe(AGENT);
        });
        expect(
            screen.queryByText(
                "Conversations go to Alice Souza's Comigo, with no automatic reply.",
            ),
        ).toBeNull();

        fireEvent.click(alice);
        const option = screen.getByRole("button", { name: /No assistant/ });
        fireEvent.click(option);
        expect(option).toHaveAttribute("aria-pressed", "true");
        await waitFor(() => {
            const where = screen.getByTestId("where").textContent ?? "";
            expect(queryParam(where, "owner")).toBeNull();
            expect(queryParam(where, "agente")).toBe("none");
        });
        const select = await screen.findByRole("combobox", {
            name: "Department that receives the conversations",
        });
        await waitFor(() => expect(select).toHaveValue(RECEPTION));
    });

    it("prefills a member from owner= in the URL", async () => {
        serve({
            integrations: [],
            members: [memberGroup([ALICE, BRUNO])],
        });
        mountAt("?passo=1&owner=user%3Aalice");

        const alice = await screen.findByRole("button", { name: /Alice Souza/ });
        await waitFor(() => expect(alice).toHaveAttribute("aria-pressed", "true"));
        expect(
            screen.getByText(
                "Conversations go to Alice Souza's Comigo, with no automatic reply.",
            ),
        ).toBeInTheDocument();
        expect(queryParam(screen.getByTestId("where").textContent ?? "", "owner")).toBe(
            "user:alice",
        );
    });

    it("prefills an owner from an existing integration and uses the fallback name", async () => {
        serve({
            integrations: [
                memberIntegration("int_member_other", "connected", "user:known_owner", {
                    phone: "5511999990000",
                }),
            ],
            members: [],
        });
        mountAt("?passo=1&owner=user%3Aknown_owner");

        expect(
            await screen.findByText(
                "Conversations go to known_owner's Comigo, with no automatic reply.",
            ),
        ).toBeInTheDocument();
        expect(screen.queryByRole("combobox")).toBeNull();
        expect(screen.getByRole("button", { name: "Next: Connect device" })).toBeEnabled();
    });

    it("ignores an unknown owner in the URL and falls back to the first assistant", async () => {
        serve({
            integrations: [],
            members: [memberGroup([ALICE])],
        });
        mountAt("?passo=1&owner=user%3Amissing");

        const assistant = await screen.findByRole("button", { name: /Example assistant/ });
        await waitFor(() => expect(assistant).toHaveAttribute("aria-pressed", "true"));
        await waitFor(() =>
            expect(
                queryParam(screen.getByTestId("where").textContent ?? "", "owner"),
            ).toBeNull(),
        );
    });

    it("creates a member-owned channel through the org route with owner_actor_id", async () => {
        const server = serve({
            integrations: [],
            members: [memberGroup([ALICE])],
            departments: [departmentFixture(RECEPTION, "Reception")],
        });
        mountAt("?passo=1&novo=1&from=team");

        fireEvent.click(await screen.findByRole("button", { name: /Alice Souza/ }));
        fireEvent.click(screen.getByRole("button", { name: "Next: Connect device" }));

        const createCalls = () =>
            server.calls.filter(
                (call) =>
                    call.method === "POST" &&
                    call.url === `/admin/v1/orgs/${ORG}/integrations`,
            );
        await waitFor(() => expect(createCalls()).toHaveLength(1));
        const createCall = createCalls()[0];
        expect(createCall?.body).toEqual({
            kind: "whatsapp",
            status: "active",
            owner_actor_id: "user:alice",
            config_json: {},
        });
        expect(createCall?.body).not.toHaveProperty("agent_id");
        await screen.findByRole("img", { name: "Scan the QR code with your phone" });
        await waitFor(() => {
            const where = screen.getByTestId("where").textContent ?? "";
            expect(queryParam(where, "owner")).toBe("user:alice");
            expect(queryParam(where, "agente")).toBeNull();
            expect(queryParam(where, "department")).toBeNull();
            expect(queryParam(where, "integration")).toBe("int_created");
            expect(queryParam(where, "passo")).toBe("2");
            expect(queryParam(where, "from")).toBe("team");
        });
        const qrCalls = server.callsFor("POST", "/whatsapp/qrcode");
        expect(qrCalls.length).toBeGreaterThanOrEqual(1);
        expect(
            qrCalls.every(
                (call) =>
                    call.url ===
                    `/admin/v1/orgs/${ORG}/integrations/int_created/whatsapp/qrcode`,
            ),
        ).toBe(true);
    });

    it("returns to Team on finish and cancel, including discard", async () => {
        serve({
            integrations: [
                integrationFixture("int_connected", "connected", "5511999990000"),
            ],
            onState: () => stateBody("connected", { phone: "5511999990000" }),
        });
        mountAt("?integration=int_connected&passo=2&from=team");
        await screen.findByText("Send a real test message");
        expect(screen.getByRole("button", { name: "Back to Team" })).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: "Finish and go to Team" }));
        await waitFor(() =>
            expect(screen.getByTestId("where").textContent).toBe(`/orgs/${ORG}/users`),
        );
        cleanup();

        serve({ integrations: [] });
        mountAt("?passo=1&agente=" + AGENT + "&from=team");
        fireEvent.click(await screen.findByRole("button", { name: "Cancel" }));
        await waitFor(() =>
            expect(screen.getByTestId("where").textContent).toBe(`/orgs/${ORG}/users`),
        );
        cleanup();

        const server = serve({ integrations: [] });
        mountAt("?agente=" + AGENT + "&passo=2&from=team");
        await screen.findByRole("img", { name: "Scan the QR code with your phone" });
        fireEvent.click(screen.getByRole("button", { name: "Back to Team" }));
        const dialog = await screen.findByRole("dialog", {
            name: "Discard this connection?",
        });
        fireEvent.click(within(dialog).getByRole("button", { name: "Discard" }));
        await waitFor(() =>
            expect(
                server.callsFor(
                    "DELETE",
                    `/admin/v1/orgs/${ORG}/integrations/int_created`,
                ),
            ).toHaveLength(1),
        );
        await waitFor(() =>
            expect(screen.getByTestId("where").textContent).toBe(`/orgs/${ORG}/users`),
        );
    });

    it("shows the member step 3 with the real test card and opens Comigo", async () => {
        serve({
            integrations: [
                memberIntegration("int_member_done", "connected", "user:alice", {
                    phone: "5511999990000",
                }),
            ],
            members: [memberGroup([ALICE])],
            departments: [departmentFixture(RECEPTION, "Reception")],
            onState: () =>
                stateBody("connected", { phone: "5511999990000", inbound: "ready" }),
        });
        mountAt("?owner=user%3Aalice&integration=int_member_done&passo=3");

        expect(
            await screen.findByText(
                "The device is connected for Alice Souza: messages go to Alice Souza's Comigo, with no automatic reply.",
            ),
        ).toBeInTheDocument();
        expect(
            screen.getByText(
                "Use another phone and send a message to +55 (11) 99999-0000. It shows up in Alice Souza's Comigo, with no automatic reply.",
            ),
        ).toBeInTheDocument();
        expect(screen.queryByText("Simulation — not sent to WhatsApp")).toBeNull();
        expect(screen.queryByRole("button", { name: "Send simulation" })).toBeNull();
        expect(screen.queryByText("The assistant ignores group messages.")).toBeNull();
        expect(screen.queryByText("Department that receives the conversations")).toBeNull();
        const personRow = screen.getByText("Person").closest(".poph-ch-wiz__summary-row");
        expect(personRow?.textContent).toContain("Alice Souza");
        const situationRow = screen
            .getByText("Status")
            .closest(".poph-ch-wiz__summary-row");
        expect(situationRow?.textContent).toContain(
            "Receiving messages · no automatic reply",
        );

        fireEvent.click(screen.getByRole("button", { name: "Open Conversations" }));
        expect((await screen.findByTestId("where")).textContent).toBe(
            `/orgs/${ORG}/inbox?scope=mine`,
        );
    });

    it("warns on the member step 3 when message receiving is not configured", async () => {
        serve({
            integrations: [
                memberIntegration("int_member_inbound", "connected", "user:alice", {
                    phone: "5511999990000",
                }),
            ],
            members: [memberGroup([ALICE])],
            onState: () =>
                stateBody("connected", {
                    phone: "5511999990000",
                    inbound: "not_configured",
                }),
        });
        mountAt("?integration=int_member_inbound&passo=3");

        expect(
            await screen.findByText("Message receiving is not set up"),
        ).toBeInTheDocument();
        expect(
            screen.getByText(
                "This server does not yet receive messages sent to the connected number, so they never reach Comigo. An administrator must set [evolution].webhook_base_url on the server and restart the service.",
            ),
        ).toBeInTheDocument();
    });

    it("shows the member-owned integration for reading only on step 1", async () => {
        serve({
            integrations: [
                memberIntegration("int_member_read", "connected", "user:alice", {
                    phone: "5511999990000",
                }),
            ],
            members: [memberGroup([ALICE])],
        });
        mountAt("?integration=int_member_read&passo=1");

        await waitFor(() => {
            const locked = document.querySelector(".poph-ch-wiz__locked");
            expect(locked?.textContent).toContain("Alice Souza");
            expect(locked?.textContent).toContain(
                "Conversations go to Alice Souza's Comigo, with no automatic reply.",
            );
        });
        expect(screen.queryByRole("button", { name: /Create new assistant/ })).toBeNull();
        expect(
            document.querySelectorAll(".poph-ch-wiz__agents .poph-ch-wiz__agent"),
        ).toHaveLength(0);
        expect(screen.queryByRole("combobox")).toBeNull();
    });
});

describe("ConnectWhatsapp member duplicate number", () => {
    afterEach(() => {
        act(() => setLocale("en-US"));
    });

    it("names a member holder as {name}'s WhatsApp in the duplicate alert", async () => {
        serve({
            integrations: [
                memberIntegration("int_holder", "connected", "user:alice", {
                    phone: "+55 (21) 97390-0086",
                }),
                channelIntegration("int_new", AGENT, "disconnected"),
            ],
            members: [memberGroup([{ actorId: "user:alice", name: "Alice" }])],
            onState: () =>
                stateBody("connected", {
                    phone: "5521973900086",
                    inbound: "ready",
                }),
        });
        mountAt("?integration=int_new&passo=2");

        const alert = await screen.findByRole("alert", {
            name: "This number is already in use",
        });
        await waitFor(() =>
            expect(
                within(alert).getByText(
                    "+55 (21) 97390-0086 is already connected to Alice's WhatsApp. Each number can have only one assistant.",
                ),
            ).toBeInTheDocument(),
        );
        expect(within(alert).queryByText(/No assistant/)).toBeNull();
        expect(
            within(alert).getByRole("button", { name: "Disconnect this number" }),
        ).toBeInTheDocument();
    });

    it("names a member holder in Portuguese and falls back to the actor id", async () => {
        act(() => setLocale("pt-BR"));
        serve({
            integrations: [
                memberIntegration("int_holder_pt", "connected", "user:mid_9", {
                    phone: "+55 (21) 97390-0086",
                }),
                channelIntegration("int_new_pt", AGENT, "disconnected"),
            ],
            members: [],
            onState: () =>
                stateBody("connected", {
                    phone: "5521973900086",
                    inbound: "ready",
                }),
        });
        mountAt("?integration=int_new_pt&passo=2");

        const alert = await screen.findByRole("alert", {
            name: ptBRWhatsapp.numberInUseTitle,
        });
        await waitFor(() =>
            expect(
                within(alert).getByText(
                    ptBRWhatsapp.numberInUseSameOrg
                        .replace("{phone}", "+55 (21) 97390-0086")
                        .replace(
                            "{channel}",
                            ptBRWhatsapp.conflictMember.replace("{name}", "mid_9"),
                        ),
                ),
            ).toBeInTheDocument(),
        );
    });
});
