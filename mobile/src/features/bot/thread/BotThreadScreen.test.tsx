import "../../../markdown/testEsm";
import type { ReactElement } from "react";

jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

const mockPush = jest.fn();
const mockReplace = jest.fn();
jest.mock("expo-router", () => ({
    useRouter: () => ({ push: mockPush, replace: mockReplace }),
    usePathname: () => "/orgs/org_1/bot/t1",
}));

jest.mock("@console/api/assistant", () => ({
    listThreads: jest.fn(),
    createThread: jest.fn(),
    sendMessage: jest.fn(),
    cancelTurn: jest.fn(),
    sendUiResults: jest.fn(),
    newClientMessageId: jest.fn(() => "client-1"),
    listTray: jest.fn(() => Promise.resolve({ items: [], next_cursor: null })),
    approveTray: jest.fn(),
    deleteTrayItem: jest.fn(),
    isReauthRequired: jest.fn(() => false),
}));

import "../../../ui/testMocks";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { SafeAreaInsetsContext } from "react-native-safe-area-context";
import {
    cancelTurn,
    createThread,
    sendMessage,
    sendUiResults,
    type AssistantStreamEvent,
    type SendMessageOptions,
} from "@console/api/assistant";
import { lastThreadByOrg, resetAssistantThreadMemory } from "@console/components/assistant/threadMemory";
import { I18nProvider, setLocale, translate } from "../../../i18n";
import { darkTokens, ThemeProvider } from "../../../theme";
import { flattenedStyle, positiveBorderWidths } from "../../../ui/testStyles";
import { BotThreadScreen } from "./BotThreadScreen";
import { resetBotThreadMessages } from "./threadMessages";

const mockSendMessage = sendMessage as unknown as jest.Mock;
const mockCancelTurn = cancelTurn as unknown as jest.Mock;
const mockSendUiResults = sendUiResults as unknown as jest.Mock;
const mockCreateThread = createThread as unknown as jest.Mock;

function wrap(ui: ReactElement) {
    return render(
        <ThemeProvider>
            <I18nProvider>{ui}</I18nProvider>
        </ThemeProvider>,
    );
}

function thread(id: string) {
    return {
        id,
        title: "New conversation",
        status: "open",
        conversation_id: `conv-${id}`,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_100_000,
        version: 1,
    };
}

let emitEvent: ((event: AssistantStreamEvent) => void) | null = null;
let finishStream: (() => void) | null = null;

function installManualStream() {
    mockSendMessage.mockImplementation(
        (
            _org: string,
            _thread: string,
            _text: string,
            _clientId: string,
            options: SendMessageOptions,
        ) =>
            new Promise<void>((resolve, reject) => {
                emitEvent = options.onEvent;
                finishStream = resolve;
                options["signal"]?.addEventListener("abort", () => {
                    const error = new Error("aborted");
                    error.name = "AbortError";
                    reject(error);
                });
            }),
    );
}

async function fireEventFromServer(event: AssistantStreamEvent) {
    await act(async () => {
        emitEvent?.(event);
    });
}

async function completeStream() {
    await act(async () => {
        finishStream?.();
        await Promise.resolve();
    });
}

async function openThread(threadId = "t1") {
    await wrap(<BotThreadScreen orgId="org_1" threadId={threadId} />);
    return screen.getByTestId("bot-thread-screen");
}

async function sendText(text: string) {
    await fireEvent.changeText(screen.getByTestId("bot-composer-input"), text);
    await fireEvent.press(screen.getByTestId("bot-send"));
}

beforeEach(() => {
    setLocale("en-US");
    resetAssistantThreadMemory();
    resetBotThreadMessages();
    mockPush.mockReset();
    mockReplace.mockReset();
    mockSendMessage.mockReset();
    mockCancelTurn.mockReset();
    mockCancelTurn.mockResolvedValue(undefined);
    mockSendUiResults.mockReset();
    mockSendUiResults.mockResolvedValue(undefined);
    mockCreateThread.mockReset();
    emitEvent = null;
    finishStream = null;
});

describe("BotThreadScreen", () => {
    it("shows the empty state and streams markdown with resource cards", async () => {
        installManualStream();
        await openThread();
        expect(screen.getByText("Start a conversation")).toBeTruthy();
        expect(lastThreadByOrg.get("org_1")).toBe("t1");
        await sendText("  Hello bot  ");
        await waitFor(() => expect(mockSendMessage).toHaveBeenCalledTimes(1));
        expect(mockSendMessage.mock.calls[0]?.slice(0, 4)).toEqual([
            "org_1",
            "t1",
            "Hello bot",
            "client-1",
        ]);
        expect(mockSendMessage.mock.calls[0]?.[4]?.["signal"]).toBeDefined();
        expect(screen.getByText("Hello bot")).toBeTruthy();
        const userBubble = screen.getByText("Hello bot").parent;
        expect(userBubble).not.toBeNull();
        expect(positiveBorderWidths(userBubble?.props.style)).toEqual([]);
        expect(flattenedStyle(userBubble?.props.style).backgroundColor).toBe(
            darkTokens.popSurfaceCard,
        );
        expect(screen.getByTestId("bot-composer-input").props.value).toBe("");

        await fireEventFromServer({
            type: "message.start",
            threadId: "t1",
            turnId: "turn-1",
            messageId: "m1",
        });
        await fireEventFromServer({ type: "message.text", delta: "# Heading\n\nPartial" });
        expect(screen.getByText("Heading")).toBeTruthy();
        expect(screen.getByText("Partial")).toBeTruthy();

        await fireEventFromServer({ type: "message.text", delta: " answer" });
        expect(screen.getByText("Partial answer")).toBeTruthy();

        await fireEventFromServer({
            type: "message.end",
            turnId: "turn-1",
            state: "done",
            reason: null,
            resources: [
                {
                    kind: "conversation",
                    ref: "conv_1",
                    title: "Customer Maria",
                    subtitle: "open · whatsapp",
                    meta: "2m",
                },
                { kind: "agent", ref: "agent_1", title: "Support Agent" },
            ],
        });
        await completeStream();
        expect(screen.getByText("Customer Maria")).toBeTruthy();
        expect(screen.getByText("Support Agent")).toBeTruthy();
        expect(screen.queryByRole("button", { name: "Support Agent" })).toBeNull();

        await fireEvent.press(screen.getByTestId("bot-resource-conversation-conv_1"));
        expect(mockPush).toHaveBeenCalledWith("/orgs/org_1/inbox/conv_1");
        await fireEvent.press(screen.getByTestId("bot-resource-agent-agent_1"));
        expect(mockPush).toHaveBeenCalledTimes(1);
        expect(mockSendUiResults).not.toHaveBeenCalled();
    });

    it("answers every ui.request with unavailable without rendering actions", async () => {
        mockSendMessage.mockImplementation(
            async (
                _org: string,
                _thread: string,
                _text: string,
                _clientId: string,
                options: SendMessageOptions,
            ) => {
                options.onEvent({
                    type: "message.start",
                    threadId: "t1",
                    turnId: "turn-9",
                    messageId: "m9",
                });
                options.onEvent({
                    type: "ui.request",
                    callId: "call-1",
                    actions: [{ type: "fill", id: "agents.greeting", value: "Hi" }],
                });
                options.onEvent({ type: "message.text", delta: "Done" });
                options.onEvent({
                    type: "message.end",
                    turnId: "turn-9",
                    state: "done",
                    reason: null,
                });
            },
        );
        await openThread();
        await sendText("Change the greeting");
        await waitFor(() =>
            expect(mockSendUiResults).toHaveBeenCalledWith("org_1", "turn-9", {
                call_id: "call-1",
                outcome: "unavailable",
            }),
        );
        await waitFor(() => expect(screen.getByText("Done")).toBeTruthy());
        expect(mockSendUiResults).toHaveBeenCalledTimes(1);
        expect(screen.queryByText("agents.greeting")).toBeNull();
        expect(screen.queryByRole("button", { name: /agents\.greeting/ })).toBeNull();
    });

    it("keeps partial text, clears the turn and appends stopped when cancelled", async () => {
        installManualStream();
        await openThread();
        await sendText("E2E:SLOW");
        await waitFor(() => expect(mockSendMessage).toHaveBeenCalledTimes(1));
        await fireEventFromServer({
            type: "message.start",
            threadId: "t1",
            turnId: "turn-7",
            messageId: "m7",
        });
        await fireEventFromServer({ type: "message.text", delta: "Partial reply" });
        expect(screen.getByText("Partial reply")).toBeTruthy();
        expect(screen.getByTestId("bot-stop")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("bot-stop"));
        await waitFor(() => expect(mockCancelTurn).toHaveBeenCalledWith("org_1", "turn-7"));
        await waitFor(() => expect(screen.getByText("Stopped.")).toBeTruthy());
        expect(screen.getByText("Partial reply")).toBeTruthy();
        expect(screen.getByTestId("bot-send")).toBeTruthy();
        expect(screen.queryByTestId("bot-thread-error")).toBeNull();
        expect(mockSendMessage.mock.calls[0]?.[4]?.["signal"].aborted).toBe(true);
    });

    it("keeps partial text and shows the error when the stream fails mid-answer", async () => {
        installManualStream();
        await openThread();
        await sendText("Question");
        await waitFor(() => expect(mockSendMessage).toHaveBeenCalledTimes(1));
        await fireEventFromServer({
            type: "message.start",
            threadId: "t1",
            turnId: "turn-5",
            messageId: "m5",
        });
        await fireEventFromServer({ type: "message.text", delta: "Before failure" });
        await fireEventFromServer({
            type: "error",
            code: "turn_failed",
            message: "The model failed",
        });
        expect(screen.getByText("Before failure")).toBeTruthy();
        expect(screen.getByTestId("bot-thread-error").props.children).toBe("The model failed");
        await completeStream();
        await waitFor(() => expect(screen.getByTestId("bot-send")).toBeTruthy());
        expect(screen.getByText("Before failure")).toBeTruthy();
    });

    it("shows an error and keeps the user message when sending fails", async () => {
        mockSendMessage.mockRejectedValue(new Error("offline"));
        await openThread();
        await sendText("Hello?");
        await waitFor(() => expect(screen.getByTestId("bot-thread-error")).toBeTruthy());
        expect(screen.getByText(translate("assistant.error"))).toBeTruthy();
        expect(screen.getByText("Hello?")).toBeTruthy();
        expect(screen.getByTestId("bot-send")).toBeTruthy();
    });

    it("navigates back to history and starts a new thread", async () => {
        mockCreateThread.mockResolvedValue(thread("t2"));
        await openThread();
        await fireEvent.press(screen.getByTestId("bot-back"));
        expect(mockPush).toHaveBeenCalledWith("/orgs/org_1/bot");
        await fireEvent.press(screen.getByTestId("bot-thread-new"));
        await waitFor(() => expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/bot/t2"));
        expect(lastThreadByOrg.get("org_1")).toBe("t2");
    });

    it("renders the 56 px header and the 56 px message bar with no borders", async () => {
        await openThread();
        const header = screen.getByTestId("bot-header");
        expect(flattenedStyle(header.props.style).minHeight).toBe(56);
        expect(positiveBorderWidths(header.props.style)).toEqual([]);
        const title = screen.getByTestId("bot-thread-title");
        expect(title.props.children).toBe(translate("assistant.headerTitle"));
        expect(flattenedStyle(title.props.style).fontSize).toBe(15);
        expect(flattenedStyle(title.props.style).lineHeight).toBe(20);
        expect(flattenedStyle(screen.getByTestId("bot-header-subtitle").props.style).lineHeight).toBe(
            16,
        );
        const bar = screen.getByTestId("bot-thread");
        expect(flattenedStyle(bar.props.style).minHeight).toBeLessThanOrEqual(56);
        expect(positiveBorderWidths(bar.props.style)).toEqual([]);
    });

    it("pads the bottom with the route safe area inset", async () => {
        await wrap(
            <SafeAreaInsetsContext.Provider
                value={{ top: 0, left: 0, right: 0, bottom: 24 }}
            >
                <BotThreadScreen orgId="org_1" threadId="t1" />
            </SafeAreaInsetsContext.Provider>,
        );
        expect(
            flattenedStyle(screen.getByTestId("bot-thread-screen").props.style).paddingBottom,
        ).toBe(24);
        expect(
            flattenedStyle(screen.getByTestId("bot-thread-screen").props.style).paddingTop,
        ).toBeUndefined();
    });

    it("hides send while streaming and sends again after stopping", async () => {
        installManualStream();
        await openThread();
        await sendText("First");
        await waitFor(() => expect(mockSendMessage).toHaveBeenCalledTimes(1));
        await fireEventFromServer({
            type: "message.start",
            threadId: "t1",
            turnId: "turn-8",
            messageId: "m8",
        });
        expect(screen.queryByTestId("bot-send")).toBeNull();
        expect(screen.getByTestId("bot-stop")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("bot-stop"));
        await waitFor(() => expect(mockCancelTurn).toHaveBeenCalledWith("org_1", "turn-8"));
        await waitFor(() => expect(screen.getByTestId("bot-send")).toBeTruthy());
        expect(screen.queryByTestId("bot-stop")).toBeNull();
        await sendText("Second");
        await waitFor(() => expect(mockSendMessage).toHaveBeenCalledTimes(2));
        expect(mockSendMessage.mock.calls[1]?.slice(0, 3)).toEqual([
            "org_1",
            "t1",
            "Second",
        ]);
    });
});
