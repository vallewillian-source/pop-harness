
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { TestTurn } from "../api/testChat";
import { setLocale as translateLocale, translate } from "../i18n";
import { PanelWhy } from "../components/PanelWhy";

const TURN_COMPLETE: TestTurn = {
    id: "turn-1",
    state: "done",
    files_out: [],
    jev: {
        call: {
            questions: 2,
            decided_by_cache: 0,
            ms: 310,
            tokens: 480,
            usage: { entry: 400, output: 80, total: 480, informed: true },
            failure: null,
        },
        decisions: [
            {
                gate: "g3",
                choice: "base",
                jev_choice: "base",
                origin: "jev",
                confidence: 0.92,
                margin: 0.61,
                reason: null,
                ms: 310,
                tokens: 240,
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
            similarity: 0.83,
            relevance: 0.0163,
        },
        {
            kind: "product",
            product: "prod-1",
            name: "Pest control",
            price_cents: 45000,
            price_text: "R$ 450,00 per visit",
            unit: "per visit",
            conditions: "Up to 50 m²",
        },
    ],
    tools: ["consultar_base", "buscar_produto"],
    timings: {
        queue_ms: 3,
        assembly_ms: 40,
        first_text_ms: 480,
        total_ms: 920,
        tool_rounds: 1,
        model: "gemini-3.8-flash-tiered",
        end_reason: "completed",
    },
    input_tokens: 120,
    output_tokens: 16,
    cost_micros: null,
    error: null,
    started_at: 1_700_000_000_000,
    finished_at: 1_700_000_000_920,
};

type Options = {
    turn?: TestTurn | null;
    error?: string | null;
    updating?: boolean;
    onTryNew?: () => void;
};

function Vitrine({ turn, error = null, updating = false, onTryNew = () => {} }: Options) {
    const [isOpen, setOpen] = useState(false);
    return (
        <>
            <button type="button" onClick={() => setOpen(true)}>
                See why (turn 1)
            </button>
            <PanelWhy
                opened={isOpen}
                number={1}
                turn={turn === undefined ? TURN_COMPLETE : turn}
                updating={updating}
                errorRead={error}
                onClose={() => setOpen(false)}
                onTryNew={onTryNew}
            />
        </>
    );
}

function open(options: Options = {}) {
    render(<Vitrine {...options} />);
    return userEvent.setup();
}

afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
});

describe("panel content", () => {
    it("shows the Jev decisions, knowledge and products with the source, tools, times and tokens", async () => {
        const user = open();
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));

        const dialog = await screen.findByRole("dialog", { name: "Why for turn 1" });

        expect(within(dialog).getByText("Turn summary")).toBeInTheDocument();
        expect(within(dialog).getByText(/136 tokens \(input 120 tokens, output 16 tokens\)/)).toBeInTheDocument();
        expect(within(dialog).getByText("not calculated in this turn (the turn does not record the cost yet)")).toBeInTheDocument();

        expect(within(dialog).getByRole("heading", { name: "G3 · Needs knowledge base, product, or neither?" })).toBeInTheDocument();
        expect(within(dialog).getByText("Answered by Jev")).toBeInTheDocument();
        expect(within(dialog).getByText("92%")).toBeInTheDocument();
        expect(within(dialog).getByText("61.0%")).toBeInTheDocument();
        expect(within(dialog).getByText("2 question(s), 0 reused from cache")).toBeInTheDocument();

        expect(within(dialog).getByText("Delivery deadline")).toBeInTheDocument();
        expect(within(dialog).getByText(/Group: Logistics/)).toBeInTheDocument();
        expect(within(dialog).getByText("Pest control")).toBeInTheDocument();
        expect(within(dialog).getByText(/R\$ 450,00 per visit/)).toBeInTheDocument();

        expect(within(dialog).getByText("consultar_base")).toBeInTheDocument();
        expect(within(dialog).getByText("Complete response")).toBeInTheDocument();
        expect(within(dialog).getByRole("progressbar", { name: "Until the first text: 480 ms of 920 ms" })).toBeInTheDocument();
    });

    it("states what was not recorded instead of inventing it", async () => {
        const user = open();
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog");

        expect(within(dialog).getByText(/the text of the question sent to Jev and the probability/)).toBeInTheDocument();
        expect(within(dialog).getByText(/link to the official source and the cut indication/)).toBeInTheDocument();
        expect(within(dialog).getByText(/the full return structure of each tool/)).toBeInTheDocument();
        expect(within(dialog).getByText(/the knowledge base search time separated/)).toBeInTheDocument();
    });

    it("a turn with no Jev, no retrieved items and no tools shows the empty states without breaking", async () => {
        const user = open({
            turn: { ...TURN_COMPLETE, jev: null, retrieved: [], tools: [], timings: null },
        });
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog");

        expect(within(dialog).getByText("No gate decided in this turn.")).toBeInTheDocument();
        expect(within(dialog).getByText("No knowledge snippet or product entered the response of this turn.")).toBeInTheDocument();
        expect(within(dialog).getByText("No tool was called in this turn.")).toBeInTheDocument();
        expect(within(dialog).getByText("The times were not recorded in this turn.")).toBeInTheDocument();
    });

    it("a failed turn shows the state and the recorded error", async () => {
        const user = open({
            turn: {
                ...TURN_COMPLETE,
                state: "failed",
                error: "LLM call cancelled",
                output_tokens: null,
                finished_at: null,
                timings: null,
            },
        });
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog");

        expect(within(dialog).getByText("Failed")).toBeInTheDocument();
        expect(within(dialog).getByText("Recorded error")).toBeInTheDocument();
        expect(within(dialog).getAllByText("LLM call cancelled").length).toBeGreaterThan(0);
        expect(within(dialog).getByText("not recorded")).toBeInTheDocument();
    });

    it("zeroed tokens (a turn that did not use the model) do not show as a measurement", async () => {
        const user = open({
            turn: { ...TURN_COMPLETE, state: "failed", input_tokens: 0, output_tokens: 0, error: "cancelled" },
        });
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog");

        const tokens = within(dialog).getByText("Model tokens").closest("div") as HTMLElement;
        expect(within(tokens).getByText("not recorded")).toBeInTheDocument();
        expect(tokens).not.toHaveTextContent(/\b0 tokens\b/);
    });

    it("the cost, when the API sends it, appears with the unit and no conversion", async () => {
        const user = open({ turn: { ...TURN_COMPLETE, cost_micros: 1820 } });
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog");

        expect(within(dialog).getByText("1,820 currency micros (the API does not report the currency)")).toBeInTheDocument();
    });
});

describe("reading, focus and closing", () => {
    it("a read error appears in the panel with Try again, and what was already on screen stays", async () => {
        const tryAction = vi.fn();
        const user = open({ error: "connection failure with the server", onTryNew: tryAction });
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog");

        expect(within(dialog).getByText("Could not refresh this turn's data")).toBeInTheDocument();
        expect(within(dialog).getByText("connection failure with the server")).toBeInTheDocument();
        expect(within(dialog).getByText("Delivery deadline")).toBeInTheDocument();

        await user.click(within(dialog).getByRole("button", { name: "Try again" }));
        expect(tryAction).toHaveBeenCalledTimes(1);
    });

    it("with the turn missing from the reading, tells to refresh the conversation", async () => {
        const user = open({ turn: null });
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog");

        expect(within(dialog).getByText(/not in the current reading of the conversation/)).toBeInTheDocument();
    });

    it("Esc closes and returns the focus to the button that opened it", async () => {
        const user = open();
        const button = screen.getByRole("button", { name: "See why (turn 1)" });
        await user.click(button);
        await screen.findByRole("dialog");

        await user.keyboard("{Escape}");

        await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
        await waitFor(() => expect(button).toHaveFocus());
    });

    it("the focus stays trapped in the panel while it is open", async () => {
        const user = open();
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog");
        await waitFor(() => expect(dialog.contains(document.activeElement)).toBe(true));
        for (let i = 0; i < 5; i += 1) {
            await user.tab();
            await waitFor(() => expect(dialog.contains(document.activeElement)).toBe(true));
        }
    });
});

describe("tool calls (HR-47c, tool_calls)", () => {
    const EXECUTED = {
        name: "enviar_arquivo",
        round: 0,
        order: 1,
        state: "executed",
        reason: null,
        duration_ms: 12,
        arguments: '{"id":"arq-1"}',
        result: "File queued for sending.",
    };

    const REFUSED = {
        name: "cart_add_item",
        round: 0,
        order: 2,
        state: "refused",
        reason: "not_enabled",
        duration_ms: 0,
        arguments: '{"token":"[redacted]","product_id":"p-1"}',
        result: "error: the tool `cart_add_item` is not enabled for this assistant",
    };

    it("an executed call shows name, round, duration, arguments and result", async () => {
        const user = open({ turn: { ...TURN_COMPLETE, tools: ["enviar_arquivo"], tool_calls: [EXECUTED] } });
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog");

        expect(within(dialog).getByText("enviar_arquivo")).toBeInTheDocument();
        expect(within(dialog).getByText("Executed")).toBeInTheDocument();
        expect(within(dialog).getByText("round 1, call 1")).toBeInTheDocument();
        expect(within(dialog).getByText("12 ms")).toBeInTheDocument();
        expect(within(dialog).getByLabelText("Arguments of enviar_arquivo").textContent).toBe('{\n  "id": "arq-1"\n}');
        expect(within(dialog).getByLabelText("Result of enviar_arquivo")).toHaveTextContent("File queued for sending.");
        expect(within(dialog).queryByText(/Reason:/)).not.toBeInTheDocument();
    });

    it("indented JSON arguments keep each value as it was stored (10.50 stays 10.50)", async () => {
        const args = '{"product":{"name":"Whitening","price":10.50},"items":[1,2],"empty":{},"list":[]}';
        const user = open({ turn: { ...TURN_COMPLETE, tools: ["cart_add_item"], tool_calls: [{ ...EXECUTED, arguments: args }] } });
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog");

        expect(within(dialog).getByLabelText("Arguments of enviar_arquivo").textContent).toBe(
            '{\n  "product": {\n    "name": "Whitening",\n    "price": 10.50\n  },\n  "items": [\n    1,\n    2\n  ],\n  "empty": {},\n  "list": []\n}',
        );
    });

    it("a truncated argument (…[truncated]) and text that is not JSON appear exactly as they came", async () => {
        const cut = `{"consulta":"${"x".repeat(40)}…[truncated]`;
        const textFree = "id=file-1; no JSON format";
        const user = open({
            turn: {
                ...TURN_COMPLETE,
                tools: ["consultar_base", "enviar_arquivo"],
                tool_calls: [
                    { ...EXECUTED, name: "consultar_base", arguments: cut, result: textFree },
                    { ...EXECUTED, order: 2, arguments: "[not closed", result: `{"ok":true}…[truncated]` },
                ],
            },
        });
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog");

        expect(within(dialog).getByLabelText("Arguments of consultar_base").textContent).toBe(cut);
        expect(within(dialog).getByLabelText("Result of consultar_base").textContent).toBe(textFree);
        expect(within(dialog).getByLabelText("Arguments of enviar_arquivo").textContent).toBe("[not closed");
        expect(within(dialog).getByLabelText("Result of enviar_arquivo").textContent).toBe('{"ok":true}…[truncated]');
    });

    it("a refused call shows the translated reason and is not confused with executed", async () => {
        const user = open({ turn: { ...TURN_COMPLETE, tools: ["cart_add_item"], tool_calls: [REFUSED] } });
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog");

        expect(within(dialog).getByText("Rejected, did not run")).toBeInTheDocument();
        expect(within(dialog).queryByText("Executed")).not.toBeInTheDocument();
        expect(within(dialog).getByText(/Reason: tool not enabled for this assistant/)).toBeInTheDocument();
        expect(within(dialog).getByText("Error returned to the model")).toBeInTheDocument();
        expect(within(dialog).getByLabelText("Arguments of cart_add_item")).toHaveTextContent("[redacted]");
        expect(within(dialog).getByText("less than 1 ms")).toBeInTheDocument();
        const card = within(dialog).getByText("cart_add_item").closest("li") as HTMLElement;
        expect(card).toHaveClass("poph-why__call--refused");
    });

    it("every refusal reason appears with the translated text", async () => {
        const reasons: Array<[string, string]> = [
            ["not_enabled", "tool not enabled for this assistant"],
            ["unknown", "unknown tool (the name does not exist in the system)"],
            ["argument_invalid", "invalid argument"],
            ["execution_error", "tool execution failed"],
            ["call_limit", "tool call limit for this message exceeded"],
            ["outside_turn", "out of this turn's scope"],
        ];
        const calls = reasons.map(([reason], index) => ({
            ...REFUSED,
            name: `tool_${index}`,
            order: index + 1,
            reason,
        }));
        const user = open({ turn: { ...TURN_COMPLETE, tool_calls: calls } });
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog");

        for (const [, label] of reasons) {
            expect(within(dialog).getByText(new RegExp(`Reason: ${label.replace(/[()]/g, "\\$&")}`))).toBeInTheDocument();
        }
        expect(within(dialog).queryByText(/not_enabled|call_limit/)).not.toBeInTheDocument();
    });

    it("a turn with no call and no tool shows the empty state, with no list", async () => {
        const user = open({ turn: { ...TURN_COMPLETE, tools: [], tool_calls: [] } });
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog");

        expect(within(dialog).getByText("No tool was called in this turn.")).toBeInTheDocument();
        expect(within(dialog).queryByRole("list", { name: "Tool calls, in the order they happened" })).not.toBeInTheDocument();
    });

    it("an old turn (tools filled, no tool_calls) shows the names and states what was not recorded", async () => {
        const withoutField = { ...TURN_COMPLETE, tools: ["consultar_base", "consultar_base"] } as Partial<TestTurn>;
        delete withoutField.tool_calls;
        const user = open({ turn: withoutField as TestTurn });
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog");

        expect(within(dialog).getByText("consultar_base")).toBeInTheDocument();
        expect(within(dialog).getByText("called 2 times")).toBeInTheDocument();
        expect(within(dialog).getByText(/State, reason,\s+duration, arguments and result were not recorded/)).toBeInTheDocument();
    });

    it("empty tool_calls with tools filled does not break and shows no detail list", async () => {
        const user = open({ turn: { ...TURN_COMPLETE, tools: ["buscar_produto"], tool_calls: [] } });
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog");

        expect(within(dialog).getByText("buscar_produto")).toBeInTheDocument();
        expect(within(dialog).queryByText("Executed")).not.toBeInTheDocument();
        expect(within(dialog).queryByText("Rejected, did not run")).not.toBeInTheDocument();
    });

    it("missing arguments or result appear as not recorded", async () => {
        const user = open({
            turn: { ...TURN_COMPLETE, tool_calls: [{ ...EXECUTED, arguments: null, result: null, duration_ms: null }] },
        });
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog");

        expect(within(dialog).getAllByText("not recorded").length).toBeGreaterThan(0);
    });
});

describe("panel labels", () => {
    it("re-renders the open panel when the locale changes", async () => {
        const user = open();
        await user.click(screen.getByRole("button", { name: "See why (turn 1)" }));
        const dialog = await screen.findByRole("dialog", { name: "Why for turn 1" });
        expect(within(dialog).getByText("Turn summary")).toBeInTheDocument();

        act(() => translateLocale("pt-BR"));

        expect(screen.getByRole("dialog", { name: translate("testChat.panelTitle", { number: 1 }) })).toBeInTheDocument();
    });
});
