import { createElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import type { Agent } from "../src/api/agents";
import type { Org } from "../src/api/client";
import type { Instructions, Structured } from "../src/api/instructions";
import {
    ActionExecutor,
    AffordanceProvider,
    AffordanceRegistry,
    PauseController,
} from "../src/assistant";
import { AgentSpeech } from "../src/screens/agents/AgentSpeech";
import { AgentWorkspaceProvider, type AgentWorkspaceValue } from "../src/components/agents/agentData";
import { GuardChangesProvider } from "../src/components/GuardChanges";
import { ConsoleModeProvider } from "../src/components/shell/mode";
import { AssistantPanel } from "../src/components/assistant/AssistantPanel";
import { FakeServer, textStream, type Call } from "../src/testing/server";

vi.mock("../src/session/Session", () => ({
    useSession: () => ({
        session: {
            token: "poph_e2e",
            level: "write",
            user: {
                id: "user_e2e",
                email: "marina@example.com",
                display_name: "Marina Souza",
                organizations: [],
            },
        },
        level: "write",
        canWrite: true,
        canAdmin: false,
    }),
}));

const ORG = "org_e2e";
const AGENT = "agent_e2e";
const THREAD = {
    id: "thr_e2e",
    title: "Evaluation",
    status: "open",
    conversation_id: "conv_e2e",
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_100_000,
    version: 1,
};

const GREETING =
    "Welcome to the clinic. I can book appointments, answer questions about opening hours, insurance and prices.";
const TAIL = "insurance and prices.";

const STRUCTURED: Structured = {
    identity: {
        name: "Beatriz",
        role: "Attendant",
        company: "Example Dentistry",
        company_description: "Dental clinic in Sao Paulo.",
    },
    principles: [
        { rule: "never quote a price outside the catalog", fallback_action: "say_dont_know" },
    ],
    scope: {
        does: GREETING,
        does_not: "gives medical advice",
        handoff: { department_id: "", reasons: [] },
    },
    flow_steps: [],
    tone: {
        language: "pt-BR",
        style: "professional",
        emoji_policy: "moderate",
        format: "simple_lists",
        extra_restrictions: "",
    },
    tools: [
        { name: "consultar_base", enabled: true, when_to_use: "a question about opening hours" },
    ],
    extra_instructions: "",
};

const INSTRUCTIONS: Instructions = {
    agent_id: AGENT,
    org_id: ORG,
    structured: STRUCTURED,
    markdown: "# Beatriz, Attendant\n",
    derived_from_json: true,
    version: 2,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
};

const AGENT_RECORD: Agent = {
    id: AGENT,
    org_id: ORG,
    name: "Beatriz",
    slug: "beatriz",
    description: "Clinic attendant",
    status: "active",
    default_department_id: null,
    human_handoff_department_id: null,
    version: 1,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
};

const ORG_RECORD = {
    id: ORG,
    name: "Example Dentistry",
    slug: "example-dentistry",
    status: "active",
    version: 1,
    config: {},
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
} as Org;

function workspace(): AgentWorkspaceValue {
    return {
        orgId: ORG,
        agentId: AGENT,
        org: ORG_RECORD,
        agent: AGENT_RECORD,
        agents: [AGENT_RECORD],
        instructions: INSTRUCTIONS,
        integrations: [],
        groups: [],
        files: [],
        tests: [],
        departments: [],
        loading: false,
        error: null,
        reload: () => undefined,
        replaceAgent: () => undefined,
        replaceInstructions: () => undefined,
        replaceIntegrations: () => undefined,
        replaceGroups: () => undefined,
        replaceFiles: () => undefined,
        replaceTests: () => undefined,
        refreshFiles: async () => undefined,
        refreshGroups: async () => undefined,
        refreshTests: async () => undefined,
    };
}

function frame(event: string, data: unknown): string {
    return `event: ${event}\ndata: ${JSON.stringify(data)}\n\n`;
}

function lastUserText(call: Call): string {
    const body = call.body as { text?: string } | undefined;
    return typeof body?.text === "string" ? body.text : "";
}

type Timings = {
    lastFrameAt: number;
    roundTrips: number[];
};

function serverFor(timings: Timings): FakeServer {
    let trayItem: Record<string, unknown> | null = null;
    return new FakeServer()
        .respond("GET", `/assistant/threads?limit=50`, {
            status: 200,
            body: { items: [THREAD], next_cursor: null },
        })
        .respond("GET", `/assistant/threads/${THREAD.id}/tray`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("POST", `/assistant/threads/${THREAD.id}/messages`, (call) => {
            const text = lastUserText(call);
            const commit = text.includes("Change the greeting");
            const frames = [
                frame("message.start", {
                    thread_id: THREAD.id,
                    turn_id: "turn_1",
                    message_id: "msg_1",
                }),
            ];
            if (commit) {
                frames.push(
                    frame("ui.request", {
                        call_id: "call_commit",
                        actions: [
                            {
                                type: "fill",
                                id: "agents.greeting",
                                value: "Welcome back. I can help with appointments and prices.",
                            },
                            { type: "click", id: "agents.save" },
                        ],
                    }),
                );
                frames.push(frame("message.text", { delta: "The change is ready in the tray." }));
            } else {
                frames.push(
                    frame("ui.request", {
                        call_id: "call_read",
                        actions: [{ type: "read", id: "agents.greeting" }],
                    }),
                );
                frames.push(frame("message.text", { delta: `The greeting ends with ${TAIL}` }));
            }
            frames.push(
                frame("message.end", {
                    turn_id: "turn_1",
                    state: "done",
                    reason: null,
                    tokens: { input: 120, output: 20 },
                }),
            );
            timings.lastFrameAt = performance.now();
            return {
                status: 200,
                headers: { "content-type": "text/event-stream" },
                stream: textStream([frames.join("")]),
            };
        })
        .respond("POST", `/assistant/turns/turn_1/ui-results`, (call) => {
            timings.roundTrips.push(performance.now() - timings.lastFrameAt);
            return {
                status: 200,
                body: {
                    call_id: (call.body as { call_id?: string })?.call_id ?? "call_1",
                    outcome: "ok",
                    snapshot_diff: null,
                    error: null,
                },
            };
        })
        .respond("POST", `/assistant/threads/${THREAD.id}/tray/approve`, (call) => {
            const ids = ((call.body as { items?: string[] })?.items ?? []).filter(Boolean);
            return {
                status: 200,
                body: {
                    thread_id: THREAD.id,
                    applied: ids.length,
                    stale: 0,
                    items: trayItem === null ? [] : [{ ...trayItem, state: "applied" }],
                },
            };
        })
        .respond("POST", `/assistant/threads/${THREAD.id}/tray`, (call) => {
            const body = call.body as Record<string, unknown>;
            trayItem = {
                id: "tray_e2e",
                thread_id: THREAD.id,
                turn_id: "turn_1",
                kind: "ui",
                affordance_id: body["affordance_id"] ?? null,
                summary: body["summary"] ?? "Save changes",
                diff: body["diff"] ?? null,
                risk: body["risk"] ?? "R1",
                destructive: body["destructive"] ?? false,
                state: "pending",
                payload: body["payload"] ?? {},
                error: null,
                created_at: Date.now(),
                updated_at: Date.now(),
                applied_at: null,
                version: 1,
            };
            return { status: 201, body: trayItem };
        });
}

function mount(server: FakeServer, registry: AffordanceRegistry): void {
    server.install();
    const h = createElement as (type: unknown, props?: unknown, ...children: unknown[]) => any;
    render(
        h(
            AffordanceProvider,
            { registry: registry, pause: new PauseController() },
            h(
                MemoryRouter,
                { initialEntries: [`/orgs/${ORG}/agents/${AGENT}/instructions`] },
                h(
                    GuardChangesProvider,
                    null,
                    h(
                        ConsoleModeProvider,
                        null,
                        h(
                            Routes,
                            null,
                            h(Route, {
                                path: "/orgs/:orgId/agents/:agentId/instructions",
                                element: h(
                                    AgentWorkspaceProvider,
                                    { value: workspace() },
                                    h(
                                        "div",
                                        null,
                                        h(AgentSpeech),
                                        h(AssistantPanel, {
                                            orgId: ORG,
                                            routeId: "agents.instructions",
                                            scope: `agent:${AGENT}`,
                                            registry: registry,
                                        }),
                                    ),
                                ),
                            }),
                        ),
                    ),
                ),
            ),
        ),
    );
}

async function send(text: string): Promise<void> {
    const user = userEvent.setup();
    const field = screen.getByRole("textbox", { name: "Tell POP Bot what you need to solve" });
    await waitFor(() => expect(field).toBeEnabled());
    await user.type(field, text);
    await user.click(screen.getByRole("button", { name: "Send" }));
}

function percentile(ordered: number[], fraction: number): number {
    if (ordered.length === 0) return 0;
    const index = Math.min(ordered.length - 1, Math.ceil(fraction * ordered.length) - 1);
    return ordered[Math.max(0, index)] ?? 0;
}

beforeEach(() => {
    vi.stubGlobal("scrollTo", vi.fn());
});

afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
});

describe("assistant e2e with the stub model", () => {
    it("runs one read scenario, one commit scenario and measures the action round trip", async () => {
        const registry = new AffordanceRegistry();
        const timings: Timings = { lastFrameAt: 0, roundTrips: [] };
        const server = serverFor(timings);
        mount(server, registry);

        await waitFor(() => {
            if (!registry.has("agents.greeting") || !registry.has("agents.save")) {
                throw new Error("the instructions affordances are not registered yet");
            }
        });
        expect(await screen.findByRole("textbox", { name: "Tell POP Bot what you need to solve" }))
            .toBeInTheDocument();

        await send("Read the full greeting and tell me the last sentence.");
        expect(await screen.findByText(`The greeting ends with ${TAIL}`)).toBeInTheDocument();
        await waitFor(() => {
            const calls = server.callsFor("POST", "/ui-results");
            expect(calls).toHaveLength(1);
            expect(calls[0]?.body).toMatchObject({ call_id: "call_read", outcome: "ok" });
            expect((calls[0]?.body as { snapshot_diff?: string }).snapshot_diff).toContain(TAIL);
        });

        await send("Change the greeting and save it.");
        expect(await screen.findByText("1 change ready")).toBeInTheDocument();
        const trayCalls = server.callsFor("POST", `/assistant/threads/${THREAD.id}/tray`);
        expect(trayCalls).toHaveLength(1);
        expect((trayCalls[0]?.body as { affordance_id?: string }).affordance_id).toBe("agents.save");
        expect(registry.get("agents.greeting")?.value).toBe(
            "Welcome back. I can help with appointments and prices.",
        );

        const user = userEvent.setup();
        await user.click(screen.getByRole("button", { name: "Approve all" }));
        expect(await screen.findByText("✓ 1 change applied")).toBeInTheDocument();
        await waitFor(() => {
            const approve = server.callsFor("POST", `/assistant/threads/${THREAD.id}/tray/approve`);
            expect(approve).toHaveLength(1);
            expect((approve[0]?.body as { items: string[] }).items).toEqual(["tray_e2e"]);
        });
        expect(timings.roundTrips.length).toBeGreaterThanOrEqual(2);
        expect(Math.max(...timings.roundTrips)).toBeLessThan(300);
        console.log(
            `PANEL_ROUND_TRIP ${timings.roundTrips.map((value) => value.toFixed(2)).join(", ")}ms`,
        );

        const executor = new ActionExecutor(registry, {
            screen: { route: "agents.instructions", level: "write", scope: `agent:${AGENT}` },
        });
        const samples: number[] = [];
        for (let index = 0; index < 20; index += 1) {
            const started = performance.now();
            const result = await executor.run([
                {
                    type: "fill",
                    id: "agents.greeting",
                    value: `Welcome back, patient ${index}. I can help with appointments.`,
                },
                { type: "click", id: "agents.save" },
            ]);
            samples.push(performance.now() - started);
            expect(result.outcome).toBe("ok");
            expect(result.trayCandidate?.affordanceId).toBe("agents.save");
        }
        samples.sort((left, right) => left - right);
        const median = percentile(samples, 0.5);
        const p95 = percentile(samples, 0.95);
        console.log(
            `ACTION_ROUND_TRIP median=${median.toFixed(2)}ms p95=${p95.toFixed(2)}ms n=${samples.length}`,
        );
        expect(median).toBeLessThanOrEqual(300);
        expect(p95).toBeLessThanOrEqual(300);
    }, 30_000);
});
