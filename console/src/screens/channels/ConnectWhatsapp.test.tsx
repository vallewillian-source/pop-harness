import { afterEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { invalidateHomeData } from "../../components/shell/homeData";
import { ConsoleModeProvider } from "../../components/shell/mode";
import { FakeServer, type Call } from "../../testing/server";
import { ConnectWhatsapp } from "./ConnectWhatsapp";

const access = vi.hoisted(() => ({ canWrite: true }));

vi.mock("../../session/Session", () => ({
    useSession: () => ({ canWrite: access.canWrite, canAdmin: access.canWrite }),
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

function integrationFixture(id: string, connectionState: string) {
    return {
        id,
        kind: "whatsapp",
        status: "active",
        connection_state: connectionState,
        version: 1,
        has_secret: true,
        configuration: {},
    };
}

function stateBody(connectionState: string) {
    return {
        status: 200,
        body: { state: "close", connection_state: connectionState },
    };
}

function qrBody(label: string) {
    return {
        status: 200,
        body: {
            qrcode: { base64: label },
            state: "close",
            connection_state: "awaiting_scan",
        },
    };
}

type ServeOptions = {
    integrations: ReturnType<typeof integrationFixture>[];
    onState?: (call: Call, count: number) => ReturnType<typeof stateBody>;
    onQr?: (call: Call, count: number) => ReturnType<typeof qrBody>;
};

function serve({ integrations, onState, onQr }: ServeOptions) {
    let stateCount = 0;
    let qrCount = 0;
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
        .respond("GET", `/agents/${AGENT}/integrations?limit=`, {
            status: 200,
            body: { items: integrations, next_cursor: null },
        })
        .respond("GET", `/agents/${AGENT}/test-chat`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
            status: 200,
            body: { items: [agentFixture()], next_cursor: null },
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
    return server;
}

function Where() {
    const location = useLocation();
    return <output data-testid="where">{`${location.pathname}${location.search}`}</output>;
}

function mount() {
    render(
        <MemoryRouter
            initialEntries={[
                `/orgs/${ORG}/channels/whatsapp/connect?passo=2&agente=${AGENT}`,
            ]}
        >
            <ConsoleModeProvider>
                <Routes>
                    <Route
                        path="/orgs/:orgId/channels/whatsapp/connect"
                        element={<ConnectWhatsapp />}
                    />
                </Routes>
                <Where />
            </ConsoleModeProvider>
        </MemoryRouter>,
    );
}

async function flushPromises() {
    await act(async () => {
        await vi.advanceTimersByTimeAsync(0);
    });
}

afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    invalidateHomeData();
    access.canWrite = true;
});

describe("ConnectWhatsapp QR lifecycle", () => {
    it("does not trust a stale stored connected state", async () => {
        const server = serve({
            integrations: [integrationFixture("int_stale", "connected")],
            onState: () => stateBody("disconnected"),
        });
        mount();

        const image = await screen.findByRole("img", { name: "Scan the QR code with your phone" });
        expect(image.getAttribute("src")).toContain("qr-1");
        expect(screen.getByTestId("where").textContent).toContain("passo=2");
        expect(screen.queryByText("Run a quick test before finishing")).toBeNull();
        expect(server.callsFor("GET", "/whatsapp/state").length).toBeGreaterThanOrEqual(1);
        expect(server.callsFor("GET", "/whatsapp/state")[0]?.url).toContain("int_stale");
        expect(server.callsFor("POST", "/whatsapp/qrcode").length).toBeGreaterThanOrEqual(1);
        expect(server.callsFor("POST", "/whatsapp/qrcode")[0]?.url).toContain("int_stale");
    });

    it("uses the connected integration when the agent has more than one", async () => {
        const server = serve({
            integrations: [
                integrationFixture("int_first", "disconnected"),
                integrationFixture("int_connected", "connected"),
            ],
            onState: () => stateBody("disconnected"),
        });
        mount();

        await screen.findByRole("img", { name: "Scan the QR code with your phone" });
        const stateCalls = server.callsFor("GET", "/whatsapp/state");
        expect(stateCalls.length).toBeGreaterThanOrEqual(1);
        expect(stateCalls.every((call) => call.url.includes("int_connected"))).toBe(true);
        const qrCalls = server.callsFor("POST", "/whatsapp/qrcode");
        expect(qrCalls.length).toBeGreaterThanOrEqual(1);
        expect(qrCalls.every((call) => call.url.includes("int_connected"))).toBe(true);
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
        mount();

        const heading = await screen.findByText(
            "Run a quick test before finishing",
            {},
            { timeout: 15_000 },
        );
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
            mount();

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
            mount();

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

