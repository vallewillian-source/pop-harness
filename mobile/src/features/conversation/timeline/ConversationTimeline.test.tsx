jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../markdown/testEsm";
import "../../../ui/testMocks";
import { fireEvent, render, screen } from "@testing-library/react-native";
import type { ConversationMessage } from "@console/api/conversation";
import { I18nProvider, setLocale } from "../../../i18n";
import { ThemeProvider } from "../../../theme";
import { ConversationTimeline, type ConversationTimelineProps } from "./ConversationTimeline";
import { buildTimelineRows, dayLabelFor } from "./timelineRows";

function message(overrides: Partial<ConversationMessage> = {}): ConversationMessage {
    return {
        id: "msg_1",
        org_id: "org_1",
        conversation_id: "conv_1",
        direction: "in",
        role: "user",
        origin: "human",
        author_id: null,
        author_name: null,
        text: "First customer message",
        attachments: null,
        turn_id: null,
        created_at: new Date(2026, 0, 15, 12, 0).getTime(),
        ...overrides,
    };
}

async function renderTimeline(overrides: Partial<ConversationTimelineProps> = {}) {
    const props: ConversationTimelineProps = {
        orgId: "org_1",
        conversationId: "conv_1",
        messages: [],
        loading: false,
        error: null,
        onRetry: jest.fn(),
        hasMore: false,
        loadingMore: false,
        onLoadMore: jest.fn(),
        unread: 0,
        unreadMarker: null,
        viewerId: "user:me",
        channel: "whatsapp",
        agentAvatar: { agentId: "agent_1", borderColor: null },
        streaming: null,
        names: { client: "Ana Paula", agent: "Bia", actor: "Marina Souza" },
        ...overrides,
    };
    return render(
        <ThemeProvider>
            <I18nProvider>
                <ConversationTimeline {...props} />
            </I18nProvider>
        </ThemeProvider>,
    );
}

beforeEach(() => {
    setLocale("en-US");
});

describe("buildTimelineRows", () => {
    it("orders day separators, the unread divider and messages chronologically", () => {
        const now = new Date(2026, 0, 16, 12, 0).getTime();
        const yesterday = new Date(2026, 0, 15, 12, 0).getTime();
        const translate = (key: string) =>
            ({
                "conversation.dayToday": "Today",
                "conversation.dayYesterday": "Yesterday",
            })[key] ?? key;
        const rows = buildTimelineRows({
            messages: [
                message({ id: "m1", created_at: yesterday }),
                message({ id: "m2", created_at: now, text: "Today question" }),
                message({
                    id: "s1",
                    role: "system",
                    origin: "system",
                    text: "Bia transferred to Reception",
                    created_at: now + 1000,
                }),
                message({
                    id: "m3",
                    created_at: now + 2000,
                    direction: "out",
                    role: "assistant",
                    origin: "agent",
                    text: "Today answer",
                }),
            ],
            unreadMarker: "m1",
            unread: 2,
            viewerId: "user:me",
            locale: "en-US",
            translate,
            now,
        });

        expect(rows.map((row) => row.kind)).toEqual([
            "day",
            "message",
            "day",
            "unread",
            "message",
            "system",
            "message",
        ]);
        expect(rows[0]).toMatchObject({ kind: "day", label: "Yesterday" });
        expect(rows[2]).toMatchObject({ kind: "day", label: "Today" });
        expect(rows[3]).toMatchObject({ kind: "unread", count: 2 });
        expect(rows[4]).toMatchObject({ kind: "message", side: "in" });
        expect(rows[5]).toMatchObject({ kind: "system" });
        expect(rows[6]).toMatchObject({ kind: "message", side: "agent" });
    });

    it("formats older days with the locale date", () => {
        const older = new Date(2026, 0, 10, 12, 0).getTime();
        const now = new Date(2026, 0, 16, 12, 0).getTime();
        const label = dayLabelFor(older, "en-US", (key) => key, now);
        expect(label).toMatch(/2026/);
        expect(label).not.toBe("conversation.dayToday");
        expect(label).not.toBe("conversation.dayYesterday");
    });
});

describe("ConversationTimeline", () => {
    it("renders message sides, author tags, system lines, the unread divider and day separators", async () => {
        const now = Date.now();
        await renderTimeline({
            messages: [
                message({ id: "msg_1", text: "What does the check-up cost?", created_at: now - 1000 }),
                message({
                    id: "msg_2",
                    direction: "out",
                    role: "assistant",
                    origin: "agent",
                    author_name: "Bia",
                    text: "The check-up includes an electrocardiogram.",
                    created_at: now,
                }),
                message({
                    id: "msg_3",
                    role: "system",
                    origin: "system",
                    text: "Bia transferred to Reception",
                    created_at: now + 1000,
                }),
                message({
                    id: "msg_4",
                    direction: "out",
                    role: "assistant",
                    origin: "human",
                    author_name: "Marina Souza",
                    text: "I can help with the appointment.",
                    created_at: now + 2000,
                }),
            ],
            unreadMarker: "msg_1",
            unread: 2,
        });

        expect(screen.getByText("What does the check-up cost?")).toBeTruthy();
        expect(
            screen.getByText("The check-up includes an electrocardiogram."),
        ).toBeTruthy();
        expect(screen.getByText("I can help with the appointment.")).toBeTruthy();
        expect(screen.getByTestId("conversation-message-author-msg_1").props.children).toBe(
            "Ana Paula",
        );
        expect(screen.getByTestId("conversation-message-author-msg_2").props.children).toBe("Bia");
        expect(screen.getByTestId("conversation-message-author-msg_4").props.children).toBe(
            "Marina Souza",
        );
        expect(screen.getByText("CLIENT")).toBeTruthy();
        expect(screen.getByText("AI ASSISTANT")).toBeTruthy();
        expect(screen.getByText("HUMAN ATTENDANT")).toBeTruthy();
        expect(screen.getByText(/Bia transferred to Reception · \d{2}:\d{2}/)).toBeTruthy();
        expect(screen.getByTestId("conversation-unread-divider")).toBeTruthy();
        expect(screen.getByText("New messages · 2")).toBeTruthy();
        expect(screen.getByText("Today")).toBeTruthy();

        expect(screen.getByTestId("conversation-message-msg_1").props.style).toMatchObject({
            justifyContent: "flex-start",
        });
        expect(screen.getByTestId("conversation-message-msg_2").props.style).toMatchObject({
            justifyContent: "flex-end",
        });
        expect(screen.getByTestId("conversation-message-msg_4").props.style).toMatchObject({
            justifyContent: "flex-end",
        });
    });

    it("shows the running turn indicator with tools and the streaming caret", async () => {
        await renderTimeline({
            streaming: { agentName: "Bia", tools: ["buscar_produto"] },
        });
        expect(screen.getByTestId("conversation-streaming")).toBeTruthy();
        expect(screen.getByText("AI ASSISTANT")).toBeTruthy();
        expect(screen.getByText("Using buscar_produto…")).toBeTruthy();
        expect(screen.getByText("Replying")).toBeTruthy();
        expect(screen.getByText("▌")).toBeTruthy();
    });

    it("shows the loading skeleton, the empty state and the error state", async () => {
        const loading = await renderTimeline({ loading: true });
        expect(screen.getByTestId("conversation-loading")).toBeTruthy();
        expect(screen.getByTestId("conversation-loading").props.accessibilityLabel).toBe(
            "Loading history",
        );
        await loading.unmount();

        const empty = await renderTimeline();
        expect(screen.getByTestId("conversation-history-empty")).toBeTruthy();
        expect(screen.getByText("No message in this conversation yet.")).toBeTruthy();
        await empty.unmount();

        const onRetry = jest.fn();
        await renderTimeline({ error: new Error("boom"), onRetry });
        expect(screen.getByTestId("conversation-history-error")).toBeTruthy();
        expect(screen.getByText("Could not load the history.")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("conversation-history-retry"));
        expect(onRetry).toHaveBeenCalledTimes(1);
    });

    it("loads more messages from the pagination button", async () => {
        const onLoadMore = jest.fn();
        await renderTimeline({
            messages: [message({ id: "msg_1" })],
            hasMore: true,
            onLoadMore,
        });
        await fireEvent.press(screen.getByTestId("conversation-load-more"));
        expect(onLoadMore).toHaveBeenCalledTimes(1);
    });

    it("shows reaction pills under their message without reaction controls", async () => {
        await renderTimeline({
            messages: [
                message({
                    id: "msg_1",
                    reactions: [
                        { emoji: "👍", count: 1, reactors: [{ kind: "account" }] },
                        { emoji: "❤️", count: 2, reactors: [{ kind: "participant" }] },
                    ],
                }),
            ],
        });
        expect(screen.getByTestId("reaction-pill-msg_1")).toBeTruthy();
        expect(screen.getByText("👍 1")).toBeTruthy();
        expect(screen.getByText("❤️ 2")).toBeTruthy();
        expect(screen.getByText("3 reactions")).toBeTruthy();
        expect(screen.queryByText("React")).toBeNull();
    });
});
