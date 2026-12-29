import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { ConsoleModeProvider } from "../../components/shell/mode";
import {
    AgentWorkspaceProvider,
    type AgentWorkspaceValue,
} from "../../components/agents/agentData";
import { setLocale } from "../../i18n";
import type {
    TestConversation,
    TestHistory,
    TestMessage,
    TestTurn,
    TurnEvent,
} from "../../api/testChat";
import { AgentTestTab } from "./AgentTestTab";

const ORG = "org_1";
const AGENT = "ag_1";
const CONVERSATION = "conv_1";
const CONVERSATION_2 = "conv_2";

const mocks = vi.hoisted(() => ({
    list: vi.fn(),
    history: vi.fn(),
    send: vi.fn(),
    create: vi.fn(),
    reopen: vi.fn(),
}));

vi.mock("../../api/testChat", async (importOriginal) => {
    const actual = await importOriginal<typeof import("../../api/testChat")>();
    return {
        ...actual,
        LATE_MESSAGE_POLL_INTERVAL_MS: 10,
        LATE_MESSAGE_POLL_MAX_ATTEMPTS: 3,
        listTestConversations: mocks.list,
        getTestHistory: mocks.history,
        sendTestMessage: mocks.send,
        createTestConversation: mocks.create,
        reopenTestConversation: mocks.reopen,
    };
});

function conversation(status: string): TestConversation {
    return {
        id: CONVERSATION,
        org_id: ORG,
        agent_id: AGENT,
        channel: "test",
        status,
        summary: null,
        version: 1,
        message_count: 0,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        last_message_at: 0,
    };
}

function historyFor(conv: TestConversation): TestHistory {
    return { conversation: conv, messages: [], turns: [] };
}

function conversationWithId(id: string): TestConversation {
    return { ...conversation("open"), id, created_at: 1_700_086_400_000 };
}

function doneTurn(): TestTurn {
    return {
        id: "turn_1",
        state: "done",
        jev: null,
        retrieved: null,
        tools: [],
        timings: null,
        input_tokens: null,
        output_tokens: null,
        cost_micros: null,
        error: null,
        files_out: [],
        started_at: 1_700_000_000_000,
        finished_at: 1_700_000_001_000,
    };
}

function clientMessage(): TestMessage {
    return {
        id: "msg_in",
        conversation_id: CONVERSATION,
        direction: "in",
        role: "user",
        text: "hello",
        attachments: [],
        turn_id: null,
        created_at: 1_700_000_000_000,
    };
}

function agentMessage(): TestMessage {
    return {
        id: "msg_out",
        conversation_id: CONVERSATION,
        direction: "out",
        role: "assistant",
        text: "Hello there",
        attachments: [],
        turn_id: "turn_1",
        created_at: 1_700_000_000_500,
    };
}

function documentMessage(): TestMessage {
    return {
        id: "msg_doc",
        conversation_id: CONVERSATION,
        direction: "out",
        role: "assistant",
        text: "Here is your document.",
        attachments: [
            {
                id: "att_doc",
                name: "proposal.pdf",
                mime: "application/pdf",
                size_bytes: 2048,
                sha256: "sha-doc",
                extraction_status: "skipped",
                has_text: false,
            },
        ],
        turn_id: null,
        created_at: 1_700_000_001_500,
    };
}

function answeredHistory(conv: TestConversation): TestHistory {
    return {
        conversation: conv,
        messages: [clientMessage(), agentMessage()],
        turns: [doneTurn()],
    };
}

function deliveredHistory(conv: TestConversation): TestHistory {
    return {
        conversation: conv,
        messages: [clientMessage(), agentMessage(), documentMessage()],
        turns: [doneTurn()],
    };
}

function queueHistory(queues: Record<string, Array<TestHistory | Promise<TestHistory>>>) {
    const indexes = new Map<string, number>();
    mocks.history.mockImplementation(
        async (_org: string, _agent: string, conversationId: string) => {
            const queue = queues[conversationId] ?? [];
            const index = indexes.get(conversationId) ?? 0;
            indexes.set(conversationId, index + 1);
            const next = queue[Math.min(index, queue.length - 1)];
            if (next !== undefined) return next;
            return historyFor(conversationWithId(conversationId));
        },
    );
}

function deferred<T>() {
    let resolve: (value: T) => void = () => undefined;
    const promise = new Promise<T>((done) => {
        resolve = done;
    });
    return { promise, resolve };
}

function sleep(milliseconds: number): Promise<void> {
    return new Promise((resolve) => {
        setTimeout(resolve, milliseconds);
    });
}

function historyCallsFor(conversationId: string): number {
    return mocks.history.mock.calls.filter((call) => call[2] === conversationId).length;
}

function workspace(): AgentWorkspaceValue {
    return {
        orgId: ORG,
        agentId: AGENT,
        org: null,
        agent: {
            id: AGENT,
            org_id: ORG,
            name: "Bia Atendente",
            slug: "bia-atendente",
            description: "",
            status: "active",
            default_department_id: null,
            human_handoff_department_id: null,
            version: 4,
            created_at: 1,
            updated_at: 1,
        },
        agents: [],
        instructions: null,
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

function build() {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/agents/${AGENT}/test-chat`]}>
            <ConsoleModeProvider>
                <AgentWorkspaceProvider value={workspace()}>
                    <AgentTestTab />
                </AgentWorkspaceProvider>
            </ConsoleModeProvider>
        </MemoryRouter>,
    );
}

function emitReopenedFlag(reopened: boolean) {
    mocks.send.mockImplementation(
        async (
            _org: string,
            _agent: string,
            _conversation: string,
            _message: unknown,
            options: { onEvent: (event: TurnEvent) => void },
        ) => {
            options.onEvent({
                kind: "mensagem",
                id: "1",
                data: {
                    conversation_id: CONVERSATION,
                    message_id: "msg_1",
                    text: "hello",
                    attachments: [],
                    reopened,
                },
            });
            options.onEvent({
                kind: "inicio",
                id: "2",
                data: { turn_id: "turn_1", agent_id: AGENT, conversation_id: CONVERSATION },
            });
            options.onEvent({ kind: "texto", id: "3", data: { delta: "Hello" } });
            options.onEvent({
                kind: "fim",
                id: "4",
                data: { turn_id: "turn_1", state: "done", text: "Hello" },
            });
        },
    );
}

async function sendHello() {
    const user = userEvent.setup();
    const field = await screen.findByPlaceholderText(
        "Write a message as if you were a customer…",
    );
    await user.type(field, "hello");
    await user.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(mocks.send).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(mocks.history.mock.calls.length).toBeGreaterThan(1));
}

describe("AgentTestTab", () => {
    beforeEach(() => {
        setLocale("en-US");
        vi.clearAllMocks();
        mocks.create.mockResolvedValue(conversation("open"));
        mocks.reopen.mockResolvedValue(conversation("open"));
    });

    it("shows the reopened notice when the message event reports reopened", async () => {
        const conv = conversation("closed");
        mocks.list.mockResolvedValue({ items: [conv], next_cursor: null });
        mocks.history.mockResolvedValue(historyFor(conv));
        emitReopenedFlag(true);
        build();

        await sendHello();

        expect(
            await screen.findByText("Conversation reopened. The AI will reply."),
        ).toBeTruthy();
    });

    it("does not show the reopened notice when the message event reports false", async () => {
        const conv = conversation("open");
        mocks.list.mockResolvedValue({ items: [conv], next_cursor: null });
        mocks.history.mockResolvedValue(historyFor(conv));
        emitReopenedFlag(false);
        build();

        await sendHello();

        expect(
            screen.queryByText("Conversation reopened. The AI will reply."),
        ).toBeNull();
    });

    it("keeps the transferred warning and the blocked composer", async () => {
        const conv = conversation("transferred");
        mocks.list.mockResolvedValue({ items: [conv], next_cursor: null });
        mocks.history.mockResolvedValue(historyFor(conv));
        build();

        const field = await screen.findByPlaceholderText(
            "Write a message as if you were a customer…",
        );
        expect(
            await screen.findByText("Conversation transferred to a person"),
        ).toBeTruthy();
        expect(field).toBeDisabled();
        expect(
            screen.getByRole("button", { name: "Reopen conversation" }),
        ).toBeTruthy();
        expect(
            screen.queryByText("Conversation reopened. The AI will reply."),
        ).toBeNull();
    });

    it("shows a document delivered after the response, once, with its download", async () => {
        const conv = conversation("open");
        mocks.list.mockResolvedValue({ items: [conv], next_cursor: null });
        queueHistory({
            [CONVERSATION]: [historyFor(conv), answeredHistory(conv), deliveredHistory(conv)],
        });
        emitReopenedFlag(false);
        build();

        await sendHello();

        expect(await screen.findByText(/proposal\.pdf/)).toBeTruthy();
        expect(screen.getAllByText(/proposal\.pdf/)).toHaveLength(1);
        expect(screen.getAllByText("Hello there")).toHaveLength(1);
        expect(screen.getByRole("button", { name: "Download proposal.pdf" })).toBeTruthy();

        const callsWhenShown = historyCallsFor(CONVERSATION);
        await sleep(80);
        expect(historyCallsFor(CONVERSATION)).toBe(callsWhenShown);
    });

    it("stops looking for late messages after the attempt limit", async () => {
        const conv = conversation("open");
        mocks.list.mockResolvedValue({ items: [conv], next_cursor: null });
        queueHistory({
            [CONVERSATION]: [historyFor(conv), answeredHistory(conv)],
        });
        emitReopenedFlag(false);
        build();

        await sendHello();

        await waitFor(() => expect(historyCallsFor(CONVERSATION)).toBe(5));
        await sleep(80);
        expect(historyCallsFor(CONVERSATION)).toBe(5);
        const logText = document.querySelector(".poph-tst__messages")?.textContent ?? "";
        expect(logText.split("Hello there")).toHaveLength(2);
    });

    it("stops looking for late messages when the conversation changes", async () => {
        const conv = conversation("open");
        const other = conversationWithId(CONVERSATION_2);
        mocks.list.mockResolvedValue({ items: [conv, other], next_cursor: null });
        mocks.create.mockResolvedValue(other);
        const pending = deferred<TestHistory>();
        queueHistory({
            [CONVERSATION]: [historyFor(conv), answeredHistory(conv), pending.promise],
            [CONVERSATION_2]: [historyFor(other)],
        });
        emitReopenedFlag(false);
        build();

        await sendHello();
        await waitFor(() => expect(historyCallsFor(CONVERSATION)).toBe(3));

        const user = userEvent.setup();
        await user.click(screen.getByRole("button", { name: "New conversation" }));
        pending.resolve(deliveredHistory(conv));
        await sleep(80);

        expect(historyCallsFor(CONVERSATION)).toBe(3);
        expect(historyCallsFor(CONVERSATION_2)).toBe(1);
        expect(screen.queryByText(/proposal\.pdf/)).toBeNull();
    });

    it("stops looking for late messages when leaving the screen", async () => {
        const conv = conversation("open");
        mocks.list.mockResolvedValue({ items: [conv], next_cursor: null });
        const pending = deferred<TestHistory>();
        queueHistory({
            [CONVERSATION]: [historyFor(conv), answeredHistory(conv), pending.promise],
        });
        emitReopenedFlag(false);
        const view = build();

        await sendHello();
        await waitFor(() => expect(historyCallsFor(CONVERSATION)).toBe(3));

        view.unmount();
        pending.resolve(deliveredHistory(conv));
        await sleep(80);

        expect(historyCallsFor(CONVERSATION)).toBe(3);
    });
});
