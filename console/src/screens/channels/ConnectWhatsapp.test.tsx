import { afterEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { invalidateHomeData } from "../../components/shell/homeData";
import { ConsoleModeProvider } from "../../components/shell/mode";
import { setLocale } from "../../i18n";
import { whatsapp as ptBRWhatsapp } from "../../i18n/pt-BR/whatsapp";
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

function integrationFixture(id: string, connectionState: string, phone?: string) {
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
        .respond("GET", `/admin/v1/orgs/${ORG}/integrations?limit=`, {
            status: 200,
            body: { items: integrations, next_cursor: null },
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

function mount(step = 2) {
    render(
        <MemoryRouter
            initialEntries={[
                `/orgs/${ORG}/channels/whatsapp/connect?passo=${step}&agente=${AGENT}`,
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
        expect(screen.queryByText("Send a real test message")).toBeNull();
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

describe("ConnectWhatsapp real test step (WA-07)", () => {
    const PHONE = "5511999990000";
    const SHOWN_PHONE = "+55 (11) 99999-0000";

    function reachStep3(inbound: string) {
        serve({
            integrations: [integrationFixture("int_real", "connected")],
            onState: () => stateBody("connected", { phone: PHONE, inbound }),
        });
        mount();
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
            mount();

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
});

