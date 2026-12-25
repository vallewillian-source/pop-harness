import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { ConsoleModeProvider } from "../../components/shell/mode";
import {
    AgentWorkspaceProvider,
    type AgentWorkspaceValue,
} from "../../components/agents/agentData";
import { saveExampleQuestions } from "../../components/setup/exampleQuestions";
import type { TestConversation, TestHistory, TurnEvent } from "../../api/testChat";
import { AgentTestTab } from "./AgentTestTab";

const ORG = "org_1";
const AGENT = "ag_1";
const QUESTIONS = [
    "How long is the frame warranty on a bicycle from Aurora Bikes Store?",
    "How much does the Trail Helmet cost?",
    "I want to speak to a human agent right now. Please transfer me.",
];

let asked = "";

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

function conversation(status = "open"): TestConversation {
    return {
        id: "conv_1",
        org_id: ORG,
        agent_id: AGENT,
        channel: "test",
        status,
        summary: null,
        version: 1,
        message_count: 2,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        last_message_at: 1_700_000_000_000,
    };
}

function history(question = ""): TestHistory {
    const conv = conversation();
    return {
        conversation: conv,
        messages:
            question === ""
                ? []
                : [
                      {
                          id: "m1",
                          conversation_id: conv.id,
                          direction: "in",
                          role: "user",
                          text: question,
                          attachments: [],
                          turn_id: "t1",
                          created_at: 1_700_000_000_000,
                      },
                      {
                          id: "m2",
                          conversation_id: conv.id,
                          direction: "out",
                          role: "assistant",
                          text: `Stub reply: ${question}`,
                          attachments: [],
                          turn_id: "t1",
                          created_at: 1_700_000_000_001,
                      },
                  ],
        turns:
            question === ""
                ? []
                : [
                      {
                          id: "t1",
                          state: "done",
                          jev: null,
                          retrieved: [],
                          tools: [],
                          tool_calls: [],
                          timings: { total_ms: 42 },
                          input_tokens: 10,
                          output_tokens: 5,
                          cost_micros: null,
                          error: null,
                          files_out: [],
                          started_at: 1_700_000_000_000,
                          finished_at: 1_700_000_000_042,
                      },
                  ],
    };
}

function workspace(): AgentWorkspaceValue {
    return {
        orgId: ORG,
        agentId: AGENT,
        org: null,
        agent: {
            id: AGENT,
            org_id: ORG,
            name: "Ava",
            slug: "ava",
            description: "",
            status: "active",
            default_department_id: null,
            human_handoff_department_id: null,
            version: 1,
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

function build(initialState: unknown = null) {
    return render(
        <MemoryRouter
            initialEntries={[
                {
                    pathname: `/orgs/${ORG}/agents/${AGENT}/test-chat`,
                    state: initialState,
                },
            ]}
        >
            <ConsoleModeProvider>
                <AgentWorkspaceProvider value={workspace()}>
                    <AgentTestTab />
                </AgentWorkspaceProvider>
            </ConsoleModeProvider>
        </MemoryRouter>,
    );
}

function questionButton(question: string) {
    return screen.getByRole("button", { name: question });
}

beforeEach(() => {
    setLocaleEnglish();
    vi.clearAllMocks();
    asked = "";
    window.sessionStorage.clear();
    mocks.list.mockResolvedValue({ items: [], next_cursor: null });
    mocks.create.mockResolvedValue(conversation());
    mocks.history.mockImplementation(async () => history(asked));
    mocks.send.mockImplementation(
        async (
            _org: string,
            _agent: string,
            _conversation: string,
            message: { text: string },
            options: { onEvent: (event: TurnEvent) => void },
        ) => {
            asked = message.text;
            options.onEvent({
                kind: "mensagem",
                id: "1",
                data: { conversation_id: "conv_1", message_id: "m1", text: asked, attachments: [] },
            });
            options.onEvent({ kind: "inicio", id: "2", data: { turn_id: "t1" } });
            options.onEvent({ kind: "texto", id: "3", data: { delta: `Stub reply: ${asked}` } });
            options.onEvent({
                kind: "fim",
                id: "4",
                data: { turn_id: "t1", state: "done", text: `Stub reply: ${asked}` },
            });
        },
    );
});

function setLocaleEnglish() {
    window.localStorage.setItem("poph-console.locale", "en-US");
}

describe("AgentTestTab suggested questions", () => {
    it("shows the three questions in order and sends the chosen one on Enter, creating the conversation", async () => {
        const user = userEvent.setup();
        build({ exampleQuestions: { questions: QUESTIONS, notice: null } });

        expect(await screen.findByRole("heading", { name: "Suggested questions" })).toBeInTheDocument();
        const list = screen.getByRole("list");
        const labels = within(list)
            .getAllByRole("button")
            .map((button) => button.textContent);
        expect(labels).toEqual(QUESTIONS);
        await waitFor(() => expect(questionButton(QUESTIONS[0]!)).toBeEnabled());

        questionButton(QUESTIONS[0]!).focus();
        await user.keyboard("{Enter}");

        await waitFor(() => expect(mocks.create).toHaveBeenCalledTimes(1));
        await waitFor(() => expect(mocks.send).toHaveBeenCalledTimes(1));
        expect(mocks.send.mock.calls[0]![3]).toEqual({ text: QUESTIONS[0], files: [] });
        expect(
            await within(screen.getByRole("log")).findByText(`Stub reply: ${QUESTIONS[0]}`),
        ).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Why →" })).toBeInTheDocument();
    });

    it("activates a question with Space in an open conversation and keeps the questions for the next send", async () => {
        const user = userEvent.setup();
        mocks.list.mockResolvedValue({ items: [conversation()], next_cursor: null });
        build({ exampleQuestions: { questions: QUESTIONS, notice: null } });
        await screen.findByRole("heading", { name: "Suggested questions" });
        expect(
            await screen.findByPlaceholderText("Write a message as if you were a customer…"),
        ).toBeInTheDocument();
        await waitFor(() => expect(questionButton(QUESTIONS[1]!)).toBeEnabled());

        questionButton(QUESTIONS[1]!).focus();
        await user.keyboard(" ");
        await waitFor(() => expect(mocks.send).toHaveBeenCalledTimes(1));
        expect(mocks.create).not.toHaveBeenCalled();
        expect(mocks.send.mock.calls[0]![3]).toEqual({ text: QUESTIONS[1], files: [] });
        expect(
            await within(screen.getByRole("log")).findByText(`Stub reply: ${QUESTIONS[1]}`),
        ).toBeInTheDocument();
        expect(questionButton(QUESTIONS[0]!)).toBeEnabled();
    });

    it("shows the pending-index warning and opens the why panel for the answer", async () => {
        const user = userEvent.setup();
        build({
            exampleQuestions: {
                questions: QUESTIONS,
                notice: "embedding model unavailable",
            },
        });
        expect(await screen.findByText("Search index pending")).toBeInTheDocument();
        expect(screen.getByText(/poph kb reindex/)).toBeInTheDocument();
        await waitFor(() => expect(questionButton(QUESTIONS[2]!)).toBeEnabled());
        questionButton(QUESTIONS[2]!).focus();
        await user.keyboard("{Enter}");
        const why = await screen.findByRole("button", { name: "Why →" });
        await user.click(why);
        expect(
            await screen.findByRole("heading", { name: "Why the assistant answered like this" }),
        ).toBeInTheDocument();
    });

    it("reads the stored example questions when the tab is reopened without route state", async () => {
        saveExampleQuestions(ORG, AGENT, { questions: QUESTIONS, notice: null });
        build();
        expect(await screen.findByRole("heading", { name: "Suggested questions" })).toBeInTheDocument();
        expect(questionButton(QUESTIONS[2]!)).toBeInTheDocument();
    });

    it("shows nothing extra for an ordinary organisation without example questions", async () => {
        build();
        expect(await screen.findByText("Pick a conversation or create a new one")).toBeInTheDocument();
        expect(screen.queryByRole("heading", { name: "Suggested questions" })).toBeNull();
    });
});
