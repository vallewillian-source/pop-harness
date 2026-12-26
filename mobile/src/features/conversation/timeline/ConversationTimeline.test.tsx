jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

jest.mock("../attachments/audioPlayer", () => {
    const React = jest.requireActual<typeof import("react")>("react");
    return {
        useAudioEngine: () => {
            const [status, setStatus] = React.useState<"ready" | "playing" | "paused">("ready");
            return {
                status,
                positionMs: status === "ready" ? 0 : 12_000,
                durationMs: 42_000,
                play: () => setStatus("playing"),
                pause: () => setStatus("paused"),
                toggle: () =>
                    setStatus((current) => (current === "playing" ? "paused" : "playing")),
                retry: () => undefined,
                seek: () => undefined,
            };
        },
    };
});

import "../../../markdown/testEsm";
import "../../../ui/testMocks";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { FlatList, StyleSheet } from "react-native";
import { clearAgentAvatarCache } from "@console/api/agentAvatars";
import { setToken } from "@console/api/client";
import { clearAvatarCache } from "@console/api/avatars";
import type { ConversationMessage } from "@console/api/conversation";
import { catalogText } from "@console/media/mediaText";
import type { MessageReply, ReplyFields, ReplyTarget } from "@console/replies/types";
import { LONG_PRESS_MS } from "../reply/SwipeToReply";
import { I18nProvider, setLocale } from "../../../i18n";
import { ThemeProvider, darkTokens } from "../../../theme";
import { flattenedStyle, positiveBorderWidths } from "../../../ui/testStyles";
import { ConversationTimeline, type ConversationTimelineProps } from "./ConversationTimeline";
import { buildTimelineRows, dayLabelFor } from "./timelineRows";

const createObjectURL = jest.fn();
const revokeObjectURL = jest.fn();
let objectUrlSequence = 0;

type AvatarResponse = {
    status: number;
    bytes?: string;
};

function stubAvatarFetch(
    respond: (url: string) => AvatarResponse = () => ({ status: 200, bytes: "image-bytes" }),
) {
    const calls: string[] = [];
    const fetchMock = jest.fn(async (input: RequestInfo | URL) => {
        const url =
            typeof input === "string"
                ? input
                : input instanceof URL
                  ? input.toString()
                  : input.url;
        calls.push(url);
        const result = respond(url);
        return {
            status: result.status,
            ok: result.status >= 200 && result.status < 300,
            headers: new Headers({
                "content-type": "image/png",
                "cache-control": "private, max-age=60",
            }),
            blob: async () => new Blob([result.bytes ?? ""]),
            arrayBuffer: async () => new TextEncoder().encode(result.bytes ?? "").buffer,
            text: async () => result.bytes ?? "",
        } as unknown as Response;
    });
    globalThis.fetch = fetchMock as unknown as typeof fetch;
    return { calls, fetchMock };
}

function message(overrides: Partial<ConversationMessage & ReplyFields> = {}): ConversationMessage & ReplyFields {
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

function timelineElement(overrides: Partial<ConversationTimelineProps> = {}) {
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
        agentAvatar: { agentId: "agent_1", avatarVersion: null, borderColor: null },
        streaming: null,
        names: { client: "Ana Paula", agent: "Bia", actor: "Marina Souza" },
        ...overrides,
    };
    return (
        <ThemeProvider>
            <I18nProvider>
                <ConversationTimeline {...props} />
            </I18nProvider>
        </ThemeProvider>
    );
}

async function renderTimeline(overrides: Partial<ConversationTimelineProps> = {}) {
    return render(timelineElement(overrides));
}

function agentMessage(overrides: Partial<ConversationMessage> = {}): ConversationMessage {
    return message({
        id: "msg_agent",
        direction: "out",
        role: "assistant",
        origin: "agent",
        author_name: "Bia",
        text: "Assistant reply",
        ...overrides,
    });
}

function humanMessage(overrides: Partial<ConversationMessage> = {}): ConversationMessage {
    return message({
        id: "msg_human",
        direction: "out",
        role: "assistant",
        origin: "human",
        author_name: "Marina Souza",
        text: "Human reply",
        ...overrides,
    });
}

beforeEach(() => {
    setLocale("en-US");
    objectUrlSequence = 0;
    createObjectURL.mockReset();
    createObjectURL.mockImplementation(() => `blob:avatar-${++objectUrlSequence}`);
    revokeObjectURL.mockReset();
    Object.defineProperty(URL, "createObjectURL", {
        configurable: true,
        writable: true,
        value: createObjectURL,
    });
    Object.defineProperty(URL, "revokeObjectURL", {
        configurable: true,
        writable: true,
        value: revokeObjectURL,
    });
    clearAvatarCache();
    clearAgentAvatarCache();
    setToken("poph_test_token");
});

afterEach(() => {
    clearAvatarCache();
    clearAgentAvatarCache();
    setToken(null);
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
    it("keeps taps in the timeline so the first swipe works while the composer is focused", async () => {
        await renderTimeline({
            messages: [message({ id: "msg_1", text: "Swipe me", can_reply: true })],
            onReply: jest.fn(),
        });
        expect(
            screen.getByTestId("conversation-timeline").props.keyboardShouldPersistTaps,
        ).toBe("always");
    });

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

    it("renders optimistic messages at the end of the conversation with sending and retry states", async () => {
        const onRetryOptimistic = jest.fn();
        await renderTimeline({
            messages: [message({ id: "msg_1", text: "Earlier message" })],
            optimistic: [
                { id: "out:1", text: "Pending hello", status: "sending" },
                { id: "out:2", text: "Failed hello", status: "failed" },
            ],
            onRetryOptimistic,
        });
        expect(screen.getByText("Earlier message")).toBeTruthy();
        expect(screen.getByText("Pending hello")).toBeTruthy();
        expect(screen.getByText("Sending…")).toBeTruthy();
        expect(screen.getByText("Failed hello")).toBeTruthy();
        expect(
            screen.queryByTestId("conversation-composer-retry-out:1"),
        ).toBeNull();
        const sendingBubble = screen.getByTestId(
            "conversation-composer-optimistic-bubble-out:1",
        );
        expect(positiveBorderWidths(sendingBubble.props.style)).toEqual([]);
        expect(flattenedStyle(sendingBubble.props.style).backgroundColor).toBe(
            darkTokens.popSuccessSoft,
        );
        expect(flattenedStyle(sendingBubble.props.style).opacity).toBe(0.72);
        const failedBubble = screen.getByTestId(
            "conversation-composer-optimistic-bubble-out:2",
        );
        expect(positiveBorderWidths(failedBubble.props.style)).toEqual([]);
        expect(flattenedStyle(failedBubble.props.style).backgroundColor).toBe(
            darkTokens.popDangerSoft,
        );
        const tree = JSON.stringify(screen.toJSON());
        expect(tree.indexOf("out:2")).toBeLessThan(tree.indexOf("msg_1"));
        await fireEvent.press(screen.getByTestId("conversation-composer-retry-out:2"));
        expect(onRetryOptimistic).toHaveBeenCalledWith("out:2");
    });

    it("shows optimistic messages when the history is empty", async () => {
        await renderTimeline({
            messages: [],
            optimistic: [{ id: "out:1", text: "Only pending", status: "sending" }],
        });
        expect(screen.queryByTestId("conversation-history-empty")).toBeNull();
        expect(screen.getByText("Only pending")).toBeTruthy();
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

describe("assistant avatars in the timeline", () => {
    it("shows the assistant photo version with the chosen ring on agent bubbles", async () => {
        const fetchStub = stubAvatarFetch();
        await renderTimeline({
            agentAvatar: { agentId: "agent_1", avatarVersion: "ver_1", borderColor: "emerald" },
            messages: [agentMessage()],
        });

        const image = await screen.findByTestId("conversation-message-avatar-msg_agent-image");
        expect(image.props.source).toEqual({ uri: "blob:avatar-1" });
        const avatar = screen.getByTestId("conversation-message-avatar-msg_agent");
        expect(StyleSheet.flatten(avatar.props.style).borderColor).toBe(
            darkTokens.pophAgentRingEmerald,
        );
        expect(fetchStub.calls).toHaveLength(1);
        expect(fetchStub.calls[0]).toContain("/admin/v1/orgs/org_1/agents/agent_1/avatar");
        expect(fetchStub.calls[0]).toContain("v=ver_1");
    });

    it("keeps initials and a valid ring when the assistant has no photo or an unknown ring colour", async () => {
        const fetchStub = stubAvatarFetch();
        await renderTimeline({
            agentAvatar: { agentId: "agent_1", avatarVersion: null, borderColor: "purple" },
            messages: [agentMessage()],
        });

        const avatar = screen.getByTestId("conversation-message-avatar-msg_agent");
        const style = StyleSheet.flatten(avatar.props.style);
        expect(style.borderColor).toBe(darkTokens.pophAgentRingBlue);
        expect(style.borderColor).toMatch(/^#[0-9a-f]{6}$/i);
        expect(screen.queryByTestId("conversation-message-avatar-msg_agent-image")).toBeNull();
        expect(screen.getByText("B")).toBeTruthy();
        await waitFor(() => expect(fetchStub.calls).toHaveLength(0));
    });

    it("falls back to initials when the assistant photo request fails", async () => {
        const fetchStub = stubAvatarFetch(() => ({ status: 500, bytes: "boom" }));
        await renderTimeline({
            agentAvatar: { agentId: "agent_1", avatarVersion: "ver_1", borderColor: "teal" },
            messages: [agentMessage()],
        });

        await waitFor(() => expect(fetchStub.calls).toHaveLength(1));
        expect(screen.queryByTestId("conversation-message-avatar-msg_agent-image")).toBeNull();
        expect(screen.getByText("B")).toBeTruthy();
    });

    it("loads the new assistant photo when the version changes", async () => {
        const fetchStub = stubAvatarFetch();
        const view = await renderTimeline({
            agentAvatar: { agentId: "agent_1", avatarVersion: "ver_1", borderColor: "teal" },
            messages: [agentMessage()],
        });
        const first = await screen.findByTestId("conversation-message-avatar-msg_agent-image");
        expect(first.props.source).toEqual({ uri: "blob:avatar-1" });

        await view.rerender(
            timelineElement({
                agentAvatar: { agentId: "agent_1", avatarVersion: "ver_2", borderColor: "teal" },
                messages: [agentMessage()],
            }),
        );
        await waitFor(() => {
            const image = screen.getByTestId("conversation-message-avatar-msg_agent-image");
            expect(image.props.source).toEqual({ uri: "blob:avatar-2" });
        });
        expect(fetchStub.calls).toHaveLength(2);
        expect(fetchStub.calls[1]).toContain("v=ver_2");
    });

    it("keeps member initials without requesting the assistant photo on human messages", async () => {
        const fetchStub = stubAvatarFetch();
        await renderTimeline({
            agentAvatar: { agentId: "agent_1", avatarVersion: "ver_1", borderColor: "teal" },
            messages: [humanMessage()],
        });

        const avatar = screen.getByTestId("conversation-message-avatar-msg_human");
        expect(StyleSheet.flatten(avatar.props.style).borderColor).toBe(
            darkTokens.popIdentityMembers,
        );
        expect(screen.queryByTestId("conversation-message-avatar-msg_human-image")).toBeNull();
        expect(screen.getByText("MS")).toBeTruthy();
        await waitFor(() => expect(fetchStub.calls).toHaveLength(0));
    });

    it("shows the assistant photo with the chosen ring on the typing bubble", async () => {
        const fetchStub = stubAvatarFetch();
        await renderTimeline({
            agentAvatar: { agentId: "agent_1", avatarVersion: "ver_1", borderColor: "amber" },
            messages: [message({ id: "msg_1" })],
            streaming: { agentName: "Bia", tools: [] },
        });

        const image = await screen.findByTestId("conversation-streaming-avatar-image");
        expect(image.props.source).toEqual({ uri: "blob:avatar-1" });
        const avatar = screen.getByTestId("conversation-streaming-avatar");
        expect(StyleSheet.flatten(avatar.props.style).borderColor).toBe(
            darkTokens.pophAgentRingAmber,
        );
        expect(fetchStub.calls).toHaveLength(1);
        expect(fetchStub.calls[0]).toContain("v=ver_1");
    });

    it("keeps initials and the default ring on the typing bubble without a photo or with a failed request", async () => {
        const fetchStub = stubAvatarFetch(() => ({ status: 500, bytes: "boom" }));
        const first = await renderTimeline({
            agentAvatar: { agentId: "agent_1", avatarVersion: null, borderColor: null },
            messages: [message({ id: "msg_1" })],
            streaming: { agentName: "Bia", tools: [] },
        });
        expect(screen.queryByTestId("conversation-streaming-avatar-image")).toBeNull();
        expect(screen.getByText("B")).toBeTruthy();
        expect(
            StyleSheet.flatten(screen.getByTestId("conversation-streaming-avatar").props.style)
                .borderColor,
        ).toBe(darkTokens.pophAgentRingBlue);
        await waitFor(() => expect(fetchStub.calls).toHaveLength(0));
        await first.unmount();

        await renderTimeline({
            agentAvatar: { agentId: "agent_1", avatarVersion: "ver_1", borderColor: "rose" },
            messages: [message({ id: "msg_1" })],
            streaming: { agentName: "Bia", tools: [] },
        });
        await waitFor(() => expect(fetchStub.calls).toHaveLength(1));
        expect(screen.queryByTestId("conversation-streaming-avatar-image")).toBeNull();
        expect(screen.getByText("B")).toBeTruthy();
        expect(
            StyleSheet.flatten(screen.getByTestId("conversation-streaming-avatar").props.style)
                .borderColor,
        ).toBe(darkTokens.pophAgentRingRose);
    });

    it("loads the new assistant photo on the typing bubble when the version changes", async () => {
        const fetchStub = stubAvatarFetch();
        const view = await renderTimeline({
            agentAvatar: { agentId: "agent_1", avatarVersion: "ver_1", borderColor: "teal" },
            messages: [message({ id: "msg_1" })],
            streaming: { agentName: "Bia", tools: [] },
        });
        const first = await screen.findByTestId("conversation-streaming-avatar-image");
        expect(first.props.source).toEqual({ uri: "blob:avatar-1" });

        await view.rerender(
            timelineElement({
                agentAvatar: { agentId: "agent_1", avatarVersion: "ver_2", borderColor: "teal" },
                messages: [message({ id: "msg_1" })],
                streaming: { agentName: "Bia", tools: [] },
            }),
        );
        await waitFor(() => {
            const image = screen.getByTestId("conversation-streaming-avatar-image");
            expect(image.props.source).toEqual({ uri: "blob:avatar-2" });
        });
        expect(fetchStub.calls).toHaveLength(2);
        expect(fetchStub.calls[1]).toContain("v=ver_2");
    });
    it("updates a message in place on message.updated without stopping audio or changing rows", async () => {
        const pending = message({
            id: "msg_audio",
            text: null,
            attachments: [
                {
                    id: "att_audio",
                    name: "voice.ogg",
                    mime: "audio/ogg",
                    size_bytes: 1200,
                    url: null,
                    kind: "audio",
                    media_state: "ready",
                    voice: true,
                    duration_ms: 42_000,
                    transcription_status: "pending",
                },
            ],
        });
        const view = await renderTimeline({ messages: [pending] });
        await fireEvent.press(screen.getByTestId("audio-toggle-att_audio"));
        expect(screen.getByTestId("audio-state-att_audio").props.children).toBe("Playing");
        expect(screen.getByTestId("audio-toggle-att_audio").props.accessibilityLabel).toBe("Pause");
        const keysBefore = screen
            .getByTestId("conversation-timeline")
            .props.data.map((row: { key: string }) => row.key);
        expect(screen.getByTestId("conversation-timeline").props.inverted).toBe(true);

        const updated = message({
            id: "msg_audio",
            text: null,
            attachments: [
                {
                    id: "att_audio",
                    name: "voice.ogg",
                    mime: "audio/ogg",
                    size_bytes: 1200,
                    url: null,
                    kind: "audio",
                    media_state: "ready",
                    voice: true,
                    duration_ms: 42_000,
                    transcription_status: "ok",
                    transcription_text: "Hi, how are you?",
                },
            ],
        });
        await view.rerender(timelineElement({ messages: [updated] }));
        expect(screen.getByTestId("audio-state-att_audio").props.children).toBe("Playing");
        expect(screen.getByTestId("audio-toggle-att_audio").props.accessibilityLabel).toBe("Pause");
        expect(screen.getByTestId("audio-transcript-text-att_audio").props.children).toBe(
            "Hi, how are you?",
        );
        expect(
            screen
                .getByTestId("conversation-timeline")
                .props.data.map((row: { key: string }) => row.key),
        ).toEqual(keysBefore);
        expect(screen.getByTestId("conversation-timeline").props.inverted).toBe(true);
    });
});

type ScrollSpyTarget = {
    scrollToIndex: (params: unknown) => void;
    scrollToOffset: (params: unknown) => void;
};

function spyFlatListScroll() {
    const prototype = FlatList.prototype as unknown as ScrollSpyTarget;
    const scrollToIndex = jest
        .spyOn(prototype, "scrollToIndex")
        .mockImplementation(() => undefined);
    const scrollToOffset = jest
        .spyOn(prototype, "scrollToOffset")
        .mockImplementation(() => undefined);
    return { scrollToIndex, scrollToOffset };
}

function quoteReply(overrides: Partial<MessageReply> = {}): MessageReply {
    return {
        message_id: "msg_orig",
        state: "linked",
        author: { kind: "contact", id: null, name: "Ana Paula", participant_number: null },
        kind: "text",
        text: "Original body",
        duration_ms: null,
        file_name: null,
        protected: false,
        thumbnail: null,
        delivery: null,
        ...overrides,
    };
}

function replyBubble(overrides: Partial<ConversationMessage & ReplyFields> = {}): ConversationMessage {
    return {
        ...message({
            id: "msg_reply",
            direction: "out",
            role: "assistant",
            origin: "human",
            author_name: "Marina Souza",
            text: "Reply body",
            created_at: new Date(2026, 0, 15, 12, 1).getTime(),
        }),
        reply: quoteReply(),
        can_reply: true,
        ...overrides,
    } as ConversationMessage;
}

function originalMessage(overrides: Partial<ConversationMessage> = {}): ConversationMessage {
    return message({
        id: "msg_orig",
        text: "Original body",
        created_at: new Date(2026, 0, 15, 12, 0).getTime(),
        ...overrides,
    });
}

describe("reply quote jump in the timeline", () => {
    let scroll: ReturnType<typeof spyFlatListScroll>;

    beforeEach(() => {
        scroll = spyFlatListScroll();
    });

    afterEach(() => {
        scroll.scrollToIndex.mockRestore();
        scroll.scrollToOffset.mockRestore();
    });

    it("scrolls to the original row with scrollToIndex and highlights the whole row", async () => {
        await renderTimeline({
            messages: [originalMessage(), replyBubble()],
        });
        await fireEvent.press(screen.getByTestId("conversation-message-quote-msg_reply"));
        expect(scroll.scrollToIndex).toHaveBeenCalledWith({
            index: 1,
            animated: true,
            viewPosition: 0.5,
        });
        const highlight = screen.getByTestId("conversation-message-highlight-msg_orig");
        expect(flattenedStyle(highlight.props.style)).toMatchObject({
            position: "absolute",
            top: -6,
            bottom: -6,
            left: -8,
            right: -8,
            borderRadius: 14,
            backgroundColor: darkTokens.popAccentSoft,
        });
    });

    it("shows the notice for each unavailable state and keeps the list still", async () => {
        const cases: Array<[MessageReply["state"], string]> = [
            ["missing", catalogText("en-US", "conversation.reply.missing")],
            ["other_conversation", catalogText("en-US", "conversation.reply.otherConversation")],
            ["other_chat", catalogText("en-US", "conversation.reply.otherChat")],
        ];
        for (const [state, text] of cases) {
            const view = await renderTimeline({
                messages: [
                    originalMessage(),
                    replyBubble({
                        reply: quoteReply({ state, message_id: null }),
                    }),
                ],
            });
            await fireEvent.press(screen.getByTestId("conversation-message-quote-msg_reply"));
            expect(screen.getByTestId("conversation-reply-notice")).toBeTruthy();
            expect(screen.getByText(text)).toBeTruthy();
            expect(screen.queryByTestId("conversation-message-highlight-msg_orig")).toBeNull();
            await view.unmount();
        }
        expect(scroll.scrollToIndex).not.toHaveBeenCalled();
    });

    it("passes the session member id and personal line context to the quote", async () => {
        const accountReply = replyBubble({
            reply: quoteReply({
                author: {
                    kind: "account",
                    id: null,
                    name: null,
                    participant_number: null,
                },
            }),
        });
        const personal = await renderTimeline({
            viewerId: "user_marina",
            isOwnerPersonalLine: true,
            messages: [originalMessage(), accountReply],
        });
        expect(
            screen.getByTestId("conversation-message-quote-msg_reply-name").props.children,
        ).toBe(catalogText("en-US", "conversation.reply.youDevice"));
        await personal.unmount();
        const outside = await renderTimeline({
            viewerId: "user_marina",
            messages: [originalMessage(), accountReply],
        });
        expect(
            screen.getByTestId("conversation-message-quote-msg_reply-name").props.children,
        ).toBe(catalogText("en-US", "conversation.reply.device"));
        await outside.unmount();
        const member = await renderTimeline({
            viewerId: "user_marina",
            messages: [
                originalMessage(),
                replyBubble({
                    reply: quoteReply({
                        author: {
                            kind: "member",
                            id: "user_marina",
                            name: "Marina",
                            participant_number: null,
                        },
                    }),
                }),
            ],
        });
        expect(
            screen.getByTestId("conversation-message-quote-msg_reply-name").props.children,
        ).toBe(catalogText("en-US", "conversation.reply.you"));
        await member.unmount();
    });

    it("auto-scrolls to the newest message when the user is at the newest edge", async () => {
        const first = message({ id: "msg_1", created_at: new Date(2026, 0, 15, 12, 0).getTime() });
        const view = await renderTimeline({ messages: [first] });
        scroll.scrollToOffset.mockClear();
        const second = message({
            id: "msg_2",
            text: "Second",
            created_at: new Date(2026, 0, 15, 12, 1).getTime(),
        });
        await view.rerender(timelineElement({ messages: [first, second] }));
        expect(scroll.scrollToOffset).toHaveBeenCalledWith({ offset: 0, animated: false });
    });

    it("interrupts the automatic scroll to the newest while jumping and resumes at the newest edge", async () => {
        const view = await renderTimeline({
            messages: [originalMessage(), replyBubble()],
        });
        await fireEvent.press(screen.getByTestId("conversation-message-quote-msg_reply"));
        scroll.scrollToOffset.mockClear();
        const newer = message({
            id: "msg_new",
            text: "Newer",
            created_at: new Date(2026, 0, 15, 12, 2).getTime(),
        });
        await view.rerender(
            timelineElement({ messages: [originalMessage(), replyBubble(), newer] }),
        );
        expect(scroll.scrollToOffset).not.toHaveBeenCalled();
        await fireEvent.scroll(screen.getByTestId("conversation-timeline"), {
            nativeEvent: { contentOffset: { y: 0 } },
        });
        const newest = message({
            id: "msg_newest",
            text: "Newest",
            created_at: new Date(2026, 0, 15, 12, 3).getTime(),
        });
        await view.rerender(
            timelineElement({ messages: [originalMessage(), replyBubble(), newer, newest] }),
        );
        expect(scroll.scrollToOffset).toHaveBeenCalledWith({ offset: 0, animated: false });
    });

    it("jumps after a late link arrives without changing the quote height or keys", async () => {
        const missing = replyBubble({
            reply: quoteReply({ state: "missing", message_id: null }),
        });
        const view = await renderTimeline({
            messages: [originalMessage(), missing],
        });
        const before = screen.getByTestId("conversation-message-quote-msg_reply");
        const beforeLine = screen.getByTestId("conversation-message-quote-msg_reply-line");
        const beforeStyle = JSON.stringify(flattenedStyle(before.props.style));
        const beforeKeys = screen
            .getByTestId("conversation-timeline")
            .props.data.map((row: { key: string }) => row.key);
        await fireEvent.press(before);
        expect(scroll.scrollToIndex).not.toHaveBeenCalled();
        expect(screen.getByTestId("conversation-reply-notice")).toBeTruthy();
        const linked = replyBubble({
            reply: quoteReply({ state: "linked", message_id: "msg_orig" }),
        });
        await view.rerender(
            timelineElement({ messages: [originalMessage(), linked] }),
        );
        const after = screen.getByTestId("conversation-message-quote-msg_reply");
        const afterLine = screen.getByTestId("conversation-message-quote-msg_reply-line");
        expect(JSON.stringify(flattenedStyle(after.props.style))).toBe(beforeStyle);
        expect(afterLine.props.numberOfLines).toBe(beforeLine.props.numberOfLines);
        expect(
            screen
                .getByTestId("conversation-timeline")
                .props.data.map((row: { key: string }) => row.key),
        ).toEqual(beforeKeys);
        await fireEvent.press(after);
        expect(scroll.scrollToIndex).toHaveBeenCalledWith({
            index: 1,
            animated: true,
            viewPosition: 0.5,
        });
        expect(screen.queryByTestId("conversation-reply-notice")).toBeNull();
    });
});

function replyTargetFixture(overrides: Partial<ReplyTarget> = {}): ReplyTarget {
    return {
        message_id: "msg_orig",
        author: { kind: "contact", id: null, name: "Ana Paula", participant_number: null },
        kind: "text",
        text: "Tem em azul?",
        duration_ms: null,
        file_name: null,
        protected: false,
        thumbnail: null,
        ...overrides,
    };
}

describe("ConversationTimeline reply interactions", () => {
    it("shows the quote on sending and failed optimistic messages", async () => {
        const reply = replyTargetFixture();
        await renderTimeline({
            messages: [message({ id: "msg_1", text: "Earlier message" })],
            optimistic: [
                { id: "out:1", text: "Pending with quote", status: "sending", reply },
                { id: "out:2", text: "Failed with quote", status: "failed", reply },
            ],
        });
        for (const id of ["out:1", "out:2"]) {
            expect(screen.getByTestId(`conversation-composer-optimistic-quote-${id}`)).toBeTruthy();
            expect(
                screen.getByTestId(`conversation-composer-optimistic-quote-${id}-line`).props
                    .children,
            ).toBeTruthy();
        }
        expect(screen.getAllByText("Tem em azul?")).toHaveLength(2);
        expect(
            screen.getByTestId("conversation-composer-optimistic-bubble-out:2").props.style,
        ).toBeDefined();
    });

    it("converts a replyable message into a reply target with the author fallback", async () => {
        const onReply = jest.fn();
        const value = message({
            id: "msg_replyable",
            direction: "in",
            author_name: null,
            text: "First customer message",
            can_reply: true,
        });
        await renderTimeline({
            messages: [value],
            names: { client: "Ana Paula", agent: "Bia", actor: "Marina Souza" },
            onReply,
        });
        const bubble = screen.getByTestId("conversation-message-bubble-msg_replyable");
        await act(async () => {
            bubble.props.onAccessibilityAction({ nativeEvent: { actionName: "reply" } });
        });
        expect(onReply).toHaveBeenCalledWith({
            message_id: "msg_replyable",
            author: { kind: "contact", id: null, name: "Ana Paula", participant_number: null },
            kind: "text",
            text: "First customer message",
            duration_ms: null,
            file_name: null,
            protected: false,
            thumbnail: null,
        });
    });

    it("forwards long press to the sheet opener after 450 ms", async () => {
        jest.useFakeTimers();
        try {
            const onOpenSheet = jest.fn();
            const value = message({
                id: "msg_sheet",
                text: "Hold for actions",
                can_reply: true,
            });
            await renderTimeline({ messages: [value], onOpenSheet });
            const swipe = screen.getByTestId("conversation-message-swipe-msg_sheet");
            const point = { pageX: 100, pageY: 300, identifier: 1, target: 1, timestamp: 1 };
            const event = {
                nativeEvent: { pageX: 100, pageY: 300, touches: [point], changedTouches: [point] },
            } as never;
            await act(async () => {
                swipe.props.onStartShouldSetResponderCapture(event);
                jest.advanceTimersByTime(LONG_PRESS_MS);
            });
            expect(onOpenSheet).toHaveBeenCalledWith(expect.objectContaining({ id: "msg_sheet" }));
        } finally {
            jest.useRealTimers();
        }
    });

    it("renders a 2000 message conversation without mounting every row", async () => {
        const base = new Date(2026, 0, 15, 12, 0).getTime();
        const messages = Array.from({ length: 2000 }, (_, index) =>
            message({
                id: `msg_${String(index).padStart(4, "0")}`,
                text: `Message ${index}`,
                created_at: base + index * 1000,
            }),
        );
        await renderTimeline({ messages });
        expect(screen.getByText("Message 1999")).toBeTruthy();
        const rendered = screen.getAllByTestId(/^conversation-message-msg_\d+$/);
        expect(rendered.length).toBeGreaterThan(0);
        expect(rendered.length).toBeLessThan(2000);
        await fireEvent.scroll(screen.getByTestId("conversation-timeline"), {
            nativeEvent: { contentOffset: { y: 400 } },
        });
    });
});
