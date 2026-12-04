
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { GuardChangesProvider } from "../components/GuardChanges";
import { AgentChatTest } from "./AgentChatTest";

const ORG = "org_1";
const AGENT = "ag_1";
const BASE = `/admin/v1/orgs/${ORG}/agents/${AGENT}/test-chat`;

type RouteEntry = {
    method: string;
    path: string;
    respond: () => Response | Promise<Response>;
};

let routes: RouteEntry[] = [];
let readConversation1: () => Response = () => json(200, historyConversation1());
let readsConversation1 = 0;

function json(status: number, body: unknown): Response {
    return new Response(JSON.stringify(body), {
        status,
        headers: { "content-type": "application/json" },
    });
}

function conversation(id: string, partial: Record<string, unknown> = {}) {
    return {
        id,
        org_id: ORG,
        agent_id: AGENT,
        channel: "test",
        status: "open",
        summary: null,
        version: 1,
        message_count: 0,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        last_message_at: null,
        ...partial,
    };
}

function message(
    id: string,
    direction: "in" | "out",
    text: string,
    created: number,
    turn: string | null = null,
) {
    return {
        id,
        conversation_id: "conv_1",
        direction,
        role: direction === "in" ? "user" : "assistant",
        text: text,
        attachments: [],
        turn_id: turn,
        created_at: created,
    };
}

const TURN_DONE = {
    id: "turno-1",
    state: "done",
    jev: {
        call: { questions: 1, decided_by_cache: 0, ms: 300, tokens: 200, usage: {}, failure: null },
        decisions: [
            {
                gate: "g3",
                choice: "base",
                jev_choice: "base",
                origin: "jev",
                confidence: 0.9,
                margin: 0.5,
                reason: null,
                ms: 300,
                tokens: 200,
            },
        ],
    },
    retrieved: [
        {
            kind: "passage",
            item: "item-1",
            title: "Delivery deadline",
            group: "Logistics",
            text: "We deliver within 5 business days.",
            similarity: 0.8,
            relevance: 0.02,
        },
    ],
    tools: ["consultar_base"],
    timings: { queue_ms: 1, assembly_ms: 20, first_text_ms: 300, total_ms: 600, tool_rounds: 1, model: "test-model", end_reason: "completed" },
    input_tokens: 100,
    output_tokens: 20,
    cost_micros: null,
    error: null,
    started_at: 1_500,
    finished_at: 2_100,
};

const TURN_FAILED = {
    id: "turno-2",
    state: "failed",
    jev: null,
    retrieved: [],
    tools: [],
    timings: null,
    input_tokens: null,
    output_tokens: null,
    cost_micros: null,
    error: "LLM call cancelled",
    started_at: 2_100,
    finished_at: 2_300,
};

function historyConversation1() {
    return {
        conversation: conversation("conv_1", { message_count: 3 }),
        messages: [
            message("m1", "in", "what is the deadline?", 1_000),
            message("m2", "out", "Received: the deadline is 5 business days.", 1_800, "turn-1"),
            message("m3", "in", "and for another city?", 2_000),
        ],
        turns: [TURN_DONE, TURN_FAILED],
    };
}

function server() {
    routes = [
        { method: "GET", path: `/admin/v1/orgs/${ORG}`, respond: () => json(200, { id: ORG, name: "Clinic" }) },
        {
            method: "GET",
            path: `/admin/v1/orgs/${ORG}/agents/${AGENT}`,
            respond: () =>
                json(200, {
                    id: AGENT,
                    org_id: ORG,
                    name: "Beatriz",
                    slug: "beatriz",
                    description: "",
                    status: "active",
                    default_department_id: null,
                    human_handoff_enabled: false,
                    human_handoff_department_id: null,
                    version: 1,
                    created_at: 1_700_000_000_000,
                    updated_at: 1_700_000_000_000,
                }),
        },
        {
            method: "GET",
            path: BASE,
            respond: () =>
                json(200, {
                    items: [conversation("conv_1", { message_count: 3 }), conversation("conv_2", { status: "transferred" })],
                    next_cursor: null,
                }),
        },
        {
            method: "GET",
            path: `${BASE}/conv_1`,
            respond: () => {
                readsConversation1 += 1;
                return readConversation1();
            },
        },
        {
            method: "GET",
            path: `${BASE}/conv_2`,
            respond: () => json(200, { conversation: conversation("conv_2"), messages: [], turns: [] }),
        },
    ];
}

function installServer() {
    vi.stubGlobal(
        "fetch",
        vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
            const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
            const path = url.split("?")[0] ?? url;
            const method = (init?.method ?? "GET").toUpperCase();
            const route = routes.find((candidate) => candidate.method === method && candidate.path === path);
            if (!route) throw new Error(`no fake route for ${method} ${url}`);
            return route.respond();
        }),
    );
}

function build() {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/agents/${AGENT}/test-chat`]}>
            <GuardChangesProvider>
                <Routes>
                    <Route path="/orgs/:orgId/agents/:agentId/test-chat" element={<AgentChatTest />} />
                </Routes>
            </GuardChangesProvider>
        </MemoryRouter>,
    );
}

beforeEach(() => {
    window.sessionStorage.clear();
    readConversation1 = () => json(200, historyConversation1());
    readsConversation1 = 0;
    server();
    installServer();
});

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("open the why from the conversation", () => {
    it("the response button opens the panel with the recorded turn and re-reads the conversation", async () => {
        const user = userEvent.setup();
        build();
        const button = await screen.findByRole("button", { name: "See why (turn 1)" });
        const readsBefore = readsConversation1;

        await user.click(button);

        const dialog = await screen.findByRole("dialog", { name: "Why for turn 1" });
        expect(within(dialog).getByText("Delivery deadline")).toBeInTheDocument();
        expect(within(dialog).getByText("Answered by Jev")).toBeInTheDocument();
        expect(within(dialog).getByText("consultar_base")).toBeInTheDocument();
        await waitFor(() => expect(readsConversation1).toBeGreaterThan(readsBefore));
    });

    it("a failed turn appears in the log with the error and opens its panel", async () => {
        const user = userEvent.setup();
        build();
        await screen.findByText("and for another city?");

        const row = screen.getByText("Turn #2 · Failed").closest("div") as HTMLElement;
        expect(within(row).getByText("LLM call cancelled")).toBeInTheDocument();

        await user.click(within(row).getByRole("button", { name: "See why (turn 2)" }));

        const dialog = await screen.findByRole("dialog", { name: "Why for turn 2" });
        expect(within(dialog).getByText("No gate decided in this turn.")).toBeInTheDocument();
        expect(within(dialog).getAllByText("LLM call cancelled").length).toBeGreaterThan(0);
    });

    it("Esc closes and the focus goes back to the button that opened it", async () => {
        const user = userEvent.setup();
        build();
        const button = await screen.findByRole("button", { name: "See why (turn 1)" });
        await user.click(button);
        await screen.findByRole("dialog");

        await user.keyboard("{Escape}");

        await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
        await waitFor(() => expect(button).toHaveFocus());
    });
});

describe("leitura e troca de conversa", () => {
    it("a failure to re-read the conversation shows the error in the panel and Try again reloads", async () => {
        const user = userEvent.setup();
        build();
        const button = await screen.findByRole("button", { name: "See why (turn 1)" });

        readConversation1 = () => json(500, { code: "internal", message: "could not read the history", details: null });
        await user.click(button);

        const dialog = await screen.findByRole("dialog", { name: "Why for turn 1" });
        expect(await within(dialog).findByText("Could not refresh this turn's data")).toBeInTheDocument();
        expect(within(dialog).getByText("Delivery deadline")).toBeInTheDocument();

        readConversation1 = () => json(200, historyConversation1());
        await user.click(within(dialog).getByRole("button", { name: "Try again" }));

        await waitFor(() =>
            expect(within(screen.getByRole("dialog")).queryByText("Could not refresh this turn's data")).not.toBeInTheDocument(),
        );
    });

    it("the panel Close button closes and returns the focus to the button that opened it", async () => {
        const user = userEvent.setup();
        build();
        const button = await screen.findByRole("button", { name: "See why (turn 1)" });
        await user.click(button);
        const dialog = await screen.findByRole("dialog");

        await user.click(within(dialog).getByRole("button", { name: "Close the why panel" }));

        await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
        await waitFor(() => expect(button).toHaveFocus());
    });
});

describe("why panel from the conversation", () => {
    it("the button, the panel and the failed turn are translated", async () => {
        const user = userEvent.setup();
        build();

        const button = await screen.findByRole("button", { name: "See why (turn 1)" });
        await user.click(button);

        const dialog = await screen.findByRole("dialog", { name: "Why for turn 1" });
        expect(within(dialog).getByText("Delivery deadline")).toBeInTheDocument();
        expect(within(dialog).getByText("Answered by Jev")).toBeInTheDocument();
        expect(within(dialog).getByText("consultar_base")).toBeInTheDocument();
        expect(within(dialog).getByText("Turn summary")).toBeInTheDocument();

        await user.keyboard("{Escape}");
        await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());

        const row = screen.getByText("Turn #2 · Failed").closest("div") as HTMLElement;
        expect(within(row).getByText("LLM call cancelled")).toBeInTheDocument();
        await user.click(within(row).getByRole("button", { name: "See why (turn 2)" }));

        const dialogTwo = await screen.findByRole("dialog", { name: "Why for turn 2" });
        expect(within(dialogTwo).getByText("No gate decided in this turn.")).toBeInTheDocument();
    });

    it("the read error and Try again appear", async () => {
        const user = userEvent.setup();
        build();
        const button = await screen.findByRole("button", { name: "See why (turn 1)" });

        readConversation1 = () => json(500, { code: "internal", message: "could not read the history", details: null });
        await user.click(button);

        const dialog = await screen.findByRole("dialog", { name: "Why for turn 1" });
        expect(await within(dialog).findByText("Could not refresh this turn's data")).toBeInTheDocument();
        expect(within(dialog).getByRole("button", { name: "Try again" })).toBeInTheDocument();

        readConversation1 = () => json(200, historyConversation1());
        await user.click(within(dialog).getByRole("button", { name: "Try again" }));
        await waitFor(() =>
            expect(within(screen.getByRole("dialog")).queryByText("Could not refresh this turn's data")).not.toBeInTheDocument(),
        );

        await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Close the why panel" }));
        await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    });
});
