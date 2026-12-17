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
    TurnEvent,
} from "../../api/testChat";
import { AgentTestTab } from "./AgentTestTab";

const ORG = "org_1";
const AGENT = "ag_1";
const CONVERSATION = "conv_1";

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
});
