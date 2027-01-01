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
jest.mock(
    "vitest",
    () => {
        const originals = new Map<string, { present: boolean; value: unknown }>();
        return {
            vi: {
                fn: jest.fn,
                stubGlobal(name: string, value: unknown) {
                    if (!originals.has(name)) {
                        originals.set(name, {
                            present: name in globalThis,
                            value: (globalThis as Record<string, unknown>)[name],
                        });
                    }
                    (globalThis as Record<string, unknown>)[name] = value;
                },
                unstubAllGlobals() {
                    for (const [name, entry] of originals) {
                        if (entry.present) {
                            (globalThis as Record<string, unknown>)[name] = entry.value;
                        } else {
                            delete (globalThis as Record<string, unknown>)[name];
                        }
                    }
                    originals.clear();
                },
            },
        };
    },
    { virtual: true },
);

import "../../../markdown/testEsm";
import "../../../ui/testMocks";
const mockClipboardSetString = jest.fn(async (_value: string) => true);
jest.mock("expo-clipboard", () => ({
    setStringAsync: (value: string) => mockClipboardSetString(value),
}));

import { act, fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { BackHandler, Dimensions, Keyboard, Platform, StyleSheet } from "react-native";
import { SafeAreaInsetsContext } from "react-native-safe-area-context";
import { clearAgentAvatarCache } from "@console/api/agentAvatars";
import { clearAvatarCache } from "@console/api/avatars";
import type { OrgEvent } from "@console/api/events";
import type { InboxConversation } from "@console/api/inbox";
import type { ConversationMessage } from "@console/api/conversation";
import { setRefreshHandler, setToken, whenExpired } from "@console/api/client";
import { FakeServer } from "@console/testing/server";
import { vi } from "vitest";
import { I18nProvider, setLocale } from "../../../i18n";
import { ThemeProvider, darkTokens } from "../../../theme";
import { installKeyboardMock } from "../../../ui/testMocks";
import { LONG_PRESS_MS } from "../reply/SwipeToReply";
import { resetComposerDrafts } from "../composer/composerState";
import { flattenedStyle } from "../../../ui/testStyles";
import ConversationScreen from "../../../../app/orgs/[orgId]/inbox/[conversationId]/index";
import ConversationDetailsRoute from "../../../../app/orgs/[orgId]/inbox/[conversationId]/details";

jest.mock("../../details", () => {
    const React = jest.requireActual<typeof import("react")>("react");
    const { Pressable, Text } = jest.requireActual("react-native");
    return {
        DetailsScreen: (props: { onBack: () => void }) =>
            React.createElement(
                Pressable,
                { testID: "details-screen-back", onPress: props.onBack },
                React.createElement(Text, null, "details back"),
            ),
    };
});

const mockPush = jest.fn();
const mockBack = jest.fn();
const mockReplace = jest.fn();
const mockReconnect = jest.fn();
const mockParams = { current: { orgId: "org_1", conversationId: "conv_1" } };
const mockPathname = { current: "/orgs/org_1/inbox/conv_1" };
const mockCanGoBack = { current: true };
const mockEvents: { current: OrgEvent[] } = { current: [] };
const mockStream = {
    status: "open" as "idle" | "connecting" | "open" | "retrying" | "failed",
    lastEventId: null as number | null,
    openGeneration: 1,
};

jest.mock("expo-router", () => ({
    useLocalSearchParams: () => mockParams.current,
    usePathname: () => mockPathname.current,
    useRouter: () => ({
        push: mockPush,
        back: mockBack,
        replace: mockReplace,
        canGoBack: () => mockCanGoBack.current,
    }),
    useFocusEffect: (effect: () => void | (() => void)) => {
        const React = jest.requireActual<typeof import("react")>("react");
        React.useEffect(effect, [effect]);
    },
}));

jest.mock("../../../shell", () => ({
    useOrgEventsContext: () => ({
        orgId: "org_1",
        events: mockEvents.current,
        status: mockStream.status,
        error: null,
        lastEventId: mockStream.lastEventId,
        openGeneration: mockStream.openGeneration,
        reconnect: mockReconnect,
        inboxUnread: 0,
        inboxUnreadConversations: {},
        internalUnread: 0,
        internalUnreadConversations: {},
        refreshUnread: jest.fn(),
        resetInternalUnread: jest.fn(),
    }),
}));

jest.mock("../../../session", () => ({
    useSession: () => ({
        session: {
            token: "poph_test_token",
            scope: "org",
            orgs: [],
            kind: "human",
            role: "operator",
            level: "write",
            user: {
                id: "user:usr_b",
                display_name: "B Operator",
                email: "b@e2e.invalid",
                organizations: [],
            },
        },
        canWrite: true,
    }),
}));

function conversation(
    overrides: Partial<InboxConversation> & { personal?: boolean } = {},
): InboxConversation & { personal?: boolean } {
    return {
        id: "conv_1",
        org_id: "org_1",
        agent_id: null,
        channel: "whatsapp",
        status: "transferred",
        external_peer: "5511999990000",
        client_name: "Ana Paula",
        agent_name: null,
        summary: null,
        target_department_id: "dep_1",
        assignee_id: null,
        version: 1,
        created_at: 1,
        updated_at: 1,
        last_message_at: 1,
        unread: 2,
        last_read_message_id: null,
        avatar_version: null,
        account_avatar_version: null,
        ...overrides,
    };
}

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
        created_at: Date.now() - 5000,
        ...overrides,
    };
}

let currentConversation: InboxConversation;
let currentMessages: ConversationMessage[];

function installServer() {
    return new FakeServer()
        .respond("GET", "/admin/v1/orgs/org_1/conversations/conv_1/messages", (call) => {
            const url = new URL(call.url, "http://localhost");
            const cursor = url.searchParams.get("cursor");
            if (cursor === null) {
                return {
                    status: 200,
                    body: { items: currentMessages, next_cursor: null },
                };
            }
            return {
                status: 200,
                body: {
                    items: currentMessages.filter((item) => item.id > cursor),
                    next_cursor: null,
                },
            };
        })
        .respond("GET", "/admin/v1/orgs/org_1/conversations/conv_1/turns", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1/conversations/conv_1/reactions", {
            status: 200,
            body: { items: [] },
        })
        .respond("POST", "/admin/v1/orgs/org_1/conversations/conv_1/read", (call) => ({
            status: 200,
            body: {
                last_read_message_id:
                    (call.body as { last_read_message_id?: unknown } | undefined)
                        ?.last_read_message_id ?? null,
            },
        }))
        .respond("GET", "/admin/v1/orgs/org_1/conversations/conv_1", {
            status: 200,
            body: currentConversation,
        })
        .respond("GET", "/members?limit=200", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/avatar", {
            status: 200,
            text: "image-bytes",
            headers: { "content-type": "image/png", "cache-control": "private, max-age=60" },
        })
        .install();
}

function element() {
    return (
        <ThemeProvider>
            <I18nProvider>
                <ConversationScreen />
            </I18nProvider>
        </ThemeProvider>
    );
}

const createObjectURL = jest.fn();
const revokeObjectURL = jest.fn();
let objectUrlSequence = 0;

beforeEach(() => {
    setLocale("en-US");
    resetComposerDrafts();
    setToken(null);
    setRefreshHandler(null);
    whenExpired(null);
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
    mockPush.mockReset();
    mockBack.mockReset();
    mockReplace.mockReset();
    mockReconnect.mockReset();
    mockCanGoBack.current = true;
    mockParams.current = { orgId: "org_1", conversationId: "conv_1" };
    mockPathname.current = "/orgs/org_1/inbox/conv_1";
    mockEvents.current = [];
    mockStream.status = "open";
    mockStream.lastEventId = null;
    mockStream.openGeneration = 1;
    currentConversation = conversation();
    currentMessages = [
        message({ id: "msg_1", text: "First customer message" }),
        message({
            id: "msg_2",
            text: "Second customer message",
            created_at: Date.now() - 1000,
        }),
    ];
});

afterEach(() => {
    resetComposerDrafts();
    vi.unstubAllGlobals();
    clearAvatarCache();
    clearAgentAvatarCache();
    setToken(null);
    setRefreshHandler(null);
    whenExpired(null);
});

describe("ConversationScreen", () => {
    it("loads the header and timeline, marks the conversation read and navigates to details and back", async () => {
        const server = installServer();
        const view = await render(element());

        await waitFor(() =>
            expect(screen.getByTestId("conversation-header-name").props.children).toBe(
                "Ana Paula",
            ),
        );
        expect(screen.getByTestId("conversation-header-status").props.children).toBe("In queue");
        expect(screen.getByTestId("conversation-header-channel").props.children).toBe("WhatsApp");
        await waitFor(() =>
            expect(screen.getByText("First customer message")).toBeTruthy(),
        );
        expect(screen.getByText("Second customer message")).toBeTruthy();
        expect(screen.getByText("New messages · 2")).toBeTruthy();

        await waitFor(() =>
            expect(
                server.callsFor("POST", "/conversations/conv_1/read"),
            ).toHaveLength(1),
        );
        expect(
            server.callsFor("POST", "/conversations/conv_1/read")[0]?.body,
        ).toEqual({ last_read_message_id: "msg_2" });
        expect(server.callsFor("GET", "/admin/v1/orgs/org_1/events")).toHaveLength(0);

        await fireEvent.press(screen.getByTestId("conversation-details-link"));
        expect(mockPush).toHaveBeenCalledWith("/orgs/org_1/inbox/conv_1/details");

        await fireEvent.press(screen.getByTestId("conversation-header-back"));
        expect(mockBack).toHaveBeenCalledTimes(1);
        mockCanGoBack.current = false;
        await fireEvent.press(screen.getByTestId("conversation-header-back"));
        expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/inbox");
        await view.unmount();
    });

    it("appends a live message from the org events stream and advances the read marker", async () => {
        const server = installServer();
        const view = await render(element());
        await waitFor(() =>
            expect(screen.getByText("Second customer message")).toBeTruthy(),
        );
        await waitFor(() =>
            expect(server.callsFor("POST", "/conversations/conv_1/read")).toHaveLength(1),
        );

        currentMessages = [
            ...currentMessages,
            message({
                id: "msg_3",
                text: "Live customer message",
                created_at: Date.now(),
            }),
        ];
        mockEvents.current = [
            {
                id: 5,
                kind: "message.created",
                conversationId: "conv_1",
                data: { conversation_id: "conv_1", direction: "in" },
            },
        ];
        await view.rerender(element());

        await waitFor(() =>
            expect(screen.getByText("Live customer message")).toBeTruthy(),
        );
        await waitFor(() =>
            expect(server.callsFor("POST", "/conversations/conv_1/read")).toHaveLength(2),
        );
        expect(
            server.callsFor("POST", "/conversations/conv_1/read")[1]?.body,
        ).toEqual({ last_read_message_id: "msg_3" });
        await view.unmount();
    });

    it("shows the running turn indicator from turn events and hides it when the turn finishes", async () => {
        installServer();
        currentConversation = conversation({ status: "open", assignee_id: null });
        const view = await render(element());
        await waitFor(() =>
            expect(screen.getByText("First customer message")).toBeTruthy(),
        );

        mockEvents.current = [
            {
                id: 7,
                kind: "turn.started",
                conversationId: "conv_1",
                data: { conversation_id: "conv_1", payload: { turn_id: "turn_9" } },
            },
        ];
        await view.rerender(element());
        await waitFor(() =>
            expect(screen.getByTestId("conversation-streaming")).toBeTruthy(),
        );
        expect(screen.getByText("Replying")).toBeTruthy();

        mockEvents.current = [
            ...mockEvents.current,
            {
                id: 8,
                kind: "turn.finished",
                conversationId: "conv_1",
                data: { conversation_id: "conv_1", payload: { turn_id: "turn_9" } },
            },
        ];
        await view.rerender(element());
        await waitFor(() =>
            expect(screen.queryByTestId("conversation-streaming")).toBeNull(),
        );
        await view.unmount();
    });

    it("shows the denied state for a conversation outside the operator access", async () => {
        new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/conversations/conv_1/messages", {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", "/admin/v1/orgs/org_1/conversations/conv_1", {
                status: 403,
                body: { code: "forbidden", message: "no access", details: null },
            })
            .install();
        const view = await render(element());
        await waitFor(() =>
            expect(screen.getByTestId("conversation-screen-error")).toBeTruthy(),
        );
        expect(screen.getByText("You do not have access to this department")).toBeTruthy();
        expect(screen.getByTestId("conversation-error-action")).toBeTruthy();
        expect(screen.getByTestId("conversation-error-back")).toBeTruthy();
        expect(screen.getByTestId("conversation-error-back").props.accessibilityLabel).toBe(
            "Back to conversations",
        );
        await view.unmount();
    });

    it("threads the assistant photo version through the bubble, typing bubble, control strip and avatar update events", async () => {
        currentConversation = conversation({
            agent_id: "agent_1",
            agent_name: "Bia",
            status: "open",
            agent_avatar_version: "ver_1",
            agent_avatar_border_color: "emerald",
        });
        currentMessages = [
            message({
                id: "msg_agent",
                direction: "out",
                role: "assistant",
                origin: "agent",
                author_name: "Bia",
                text: "Assistant answer",
                turn_id: "turn_1",
            }),
            message({ id: "msg_1", text: "First customer message" }),
        ];
        const server = installServer();
        const view = await render(element());

        const bubble = await screen.findByTestId(
            "conversation-message-avatar-msg_agent-image",
        );
        expect(bubble.props.source).toEqual({ uri: "blob:avatar-1" });
        expect(
            StyleSheet.flatten(
                screen.getByTestId("conversation-message-avatar-msg_agent").props.style,
            ).borderColor,
        ).toBe(darkTokens.pophAgentRingEmerald);
        await fireEvent.press(screen.getByTestId("conversation-control-open"));
        await screen.findByTestId("conversation-control-sheet");
        const strip = await screen.findByTestId("conversation-control-avatar-image");
        expect(strip.props.source).toEqual({ uri: "blob:avatar-1" });
        expect(server.callsFor("GET", "/agents/agent_1/avatar")).toHaveLength(1);

        mockEvents.current = [
            {
                id: 1,
                kind: "turn.started",
                conversationId: "conv_1",
                data: { conversation_id: "conv_1", payload: { turn_id: "turn_9" } },
            },
        ];
        await view.rerender(element());
        const streaming = await screen.findByTestId("conversation-streaming-avatar-image");
        expect(streaming.props.source).toEqual({ uri: "blob:avatar-1" });

        mockEvents.current = [
            ...mockEvents.current,
            {
                id: 2,
                kind: "agent.avatar",
                conversationId: null,
                data: {
                    agent_id: "agent_1",
                    avatar_version: "ver_2",
                    avatar_border_color: "amber",
                },
            },
        ];
        await view.rerender(element());
        await waitFor(() => {
            expect(
                screen.getByTestId("conversation-message-avatar-msg_agent-image").props.source,
            ).toEqual({ uri: "blob:avatar-2" });
        });
        expect(
            screen.getByTestId("conversation-streaming-avatar-image").props.source,
        ).toEqual({ uri: "blob:avatar-2" });
        expect(
            screen.getByTestId("conversation-control-avatar-image").props.source,
        ).toEqual({ uri: "blob:avatar-2" });
        expect(
            StyleSheet.flatten(
                screen.getByTestId("conversation-message-avatar-msg_agent").props.style,
            ).borderColor,
        ).toBe(darkTokens.pophAgentRingAmber);
        expect(
            server
                .callsFor("GET", "/agents/agent_1/avatar")
                .some((call) => call.url.includes("v=ver_2")),
        ).toBe(true);
        await view.unmount();
    });

    it("opens details and goes back inside Interno from the internal line route", async () => {
        mockPathname.current = "/orgs/org_1/internal/line/conv_1";
        installServer();
        const view = await render(element());

        await waitFor(() =>
            expect(screen.getByTestId("conversation-header-name").props.children).toBe(
                "Ana Paula",
            ),
        );
        expect(mockReplace).not.toHaveBeenCalled();

        await fireEvent.press(screen.getByTestId("conversation-details-link"));
        expect(mockPush).toHaveBeenCalledWith("/orgs/org_1/internal/line/conv_1/details");

        await fireEvent.press(screen.getByTestId("conversation-header-back"));
        expect(mockBack).toHaveBeenCalledTimes(1);
        mockCanGoBack.current = false;
        await fireEvent.press(screen.getByTestId("conversation-header-back"));
        expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/internal");
        await view.unmount();
    });

    it("redirects a personal conversation from the inbox link when agent_id is null", async () => {
        currentConversation = conversation({
            agent_id: null,
            channel_owner_actor_id: "user:alice",
        });
        installServer();
        const view = await render(element());

        await waitFor(() =>
            expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/internal/line/conv_1"),
        );
        await view.unmount();
    });

    it("redirects a personal conversation from the inbox link when agent_id is set", async () => {
        currentConversation = conversation({
            agent_id: "agent_1",
            agent_name: "Bia",
            channel_owner_actor_id: "user:alice",
        });
        installServer();
        const view = await render(element());

        await waitFor(() =>
            expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/internal/line/conv_1"),
        );
        await view.unmount();
    });

    it("redirects a company-line personal conversation from the inbox notification link to Interno", async () => {
        currentConversation = conversation({
            agent_id: "agent_1",
            agent_name: "Bia",
            personal: true,
        });
        installServer();
        const view = await render(element());

        await waitFor(() =>
            expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/internal/line/conv_1"),
        );
        await view.unmount();
    });

    it("shows the Personal tag and hides handback and takeover on a personal conversation", async () => {
        setLocale("pt-BR");
        mockPathname.current = "/orgs/org_1/internal/line/conv_1";
        currentConversation = conversation({
            agent_id: "agent_1",
            agent_name: "Bia",
            status: "open",
            assignee_id: "user:usr_b",
            assignee: { id: "user:usr_b", name: "B Operator" },
            personal: true,
        });
        installServer();
        const view = await render(element());

        await waitFor(() =>
            expect(screen.getByTestId("conversation-header-name").props.children).toBe(
                "Ana Paula",
            ),
        );
        expect(screen.getByTestId("conversation-personal-tag")).toBeTruthy();
        expect(screen.getByText("Pessoal")).toBeTruthy();
        expect(screen.queryByTestId("conversation-control-handback")).toBeNull();
        expect(screen.queryByTestId("conversation-control-takeover")).toBeNull();
        await fireEvent.press(screen.getByTestId("conversation-control-open"));
        expect(screen.queryByTestId("conversation-control-handback")).toBeNull();
        await view.unmount();
    });

    it("does not redirect a company conversation from the inbox link", async () => {
        installServer();
        const view = await render(element());

        await waitFor(() =>
            expect(screen.getByTestId("conversation-header-name").props.children).toBe(
                "Ana Paula",
            ),
        );
        expect(mockReplace).not.toHaveBeenCalled();
        await view.unmount();
    });

    it("does not redirect a personal conversation already inside Interno and returns to Interno", async () => {
        setLocale("pt-BR");
        mockPathname.current = "/orgs/org_1/internal/line/conv_1";
        currentConversation = conversation({
            agent_id: null,
            channel_owner_actor_id: "user:alice",
        });
        installServer();
        const view = await render(element());

        await waitFor(() =>
            expect(screen.getByTestId("conversation-header-name").props.children).toBe(
                "Ana Paula",
            ),
        );
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-title").props.children).toBe(
                "WhatsApp de alice",
            ),
        );
        expect(screen.queryByTestId("conversation-control-handback")).toBeNull();
        expect(mockReplace).not.toHaveBeenCalled();
        await fireEvent.press(screen.getByTestId("conversation-header-back"));
        expect(mockBack).toHaveBeenCalledTimes(1);
        mockCanGoBack.current = false;
        await fireEvent.press(screen.getByTestId("conversation-header-back"));
        expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/internal");
        await view.unmount();
    });

    it("redirects personal details from the inbox link to the internal line details", async () => {
        mockPathname.current = "/orgs/org_1/inbox/conv_1/details";
        currentConversation = conversation({
            agent_id: "agent_1",
            agent_name: "Bia",
            channel_owner_actor_id: "user:alice",
        });
        installServer();
        const view = await render(<ConversationDetailsRoute />);

        await waitFor(() =>
            expect(mockReplace).toHaveBeenCalledWith(
                "/orgs/org_1/internal/line/conv_1/details",
            ),
        );
        await view.unmount();
    });

    it("goes back from internal line details to the conversation with and without history", async () => {
        mockPathname.current = "/orgs/org_1/internal/line/conv_1/details";
        currentConversation = conversation({
            agent_id: null,
            channel_owner_actor_id: "user:alice",
        });
        installServer();
        const view = await render(<ConversationDetailsRoute />);

        await waitFor(() => expect(screen.getByTestId("details-screen-back")).toBeTruthy());
        expect(mockReplace).not.toHaveBeenCalled();

        await fireEvent.press(screen.getByTestId("details-screen-back"));
        expect(mockBack).toHaveBeenCalledTimes(1);
        mockCanGoBack.current = false;
        await fireEvent.press(screen.getByTestId("details-screen-back"));
        expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/internal/line/conv_1");
        await view.unmount();
    });

    it("shows the header with a back arrow and a 36 px control skeleton while loading", async () => {
        const server = installServer();
        const baseFetch = globalThis.fetch;
        let release: (() => void) | null = null;
        globalThis.fetch = jest.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
            const url =
                typeof input === "string"
                    ? input
                    : input instanceof URL
                      ? input.toString()
                      : input.url;
            const method = (init?.method ?? "GET").toUpperCase();
            if (method === "GET" && url.endsWith("/conversations/conv_1")) {
                await new Promise<void>((resolve) => {
                    release = resolve;
                });
            }
            return baseFetch(input, init);
        }) as unknown as typeof fetch;
        const view = await render(element());
        expect(screen.getByTestId("conversation-screen-loading")).toBeTruthy();
        expect(screen.getByTestId("conversation-header")).toBeTruthy();
        expect(screen.getByTestId("conversation-header-back")).toBeTruthy();
        expect(
            flattenedStyle(screen.getByTestId("conversation-control-skeleton").props.style)
                .height,
        ).toBe(36);
        expect(screen.queryByTestId("conversation-control-strip")).toBeNull();
        await waitFor(() => expect(release).not.toBeNull());
        await act(async () => {
            release?.();
        });
        await waitFor(() =>
            expect(screen.getByTestId("conversation-header-name").props.children).toBe(
                "Ana Paula",
            ),
        );
        expect(server.callsFor("GET", "/conversations/conv_1").length).toBeGreaterThanOrEqual(1);
        await view.unmount();
    });

    it("keeps the header and message field visible and hides the strip when the keyboard leaves 400 px", async () => {
        const keyboard = installKeyboardMock();
        const originalWindow = Dimensions.get("window");
        const originalScreen = Dimensions.get("screen");
        await act(async () => {
            Dimensions.set({
                window: { ...originalWindow, width: 390, height: 844 },
                screen: { ...originalScreen, width: 390, height: 844 },
            });
        });
        try {
            installServer();
            const view = await render(element());
            await waitFor(() =>
                expect(screen.getByText("First customer message")).toBeTruthy(),
            );
            expect(screen.getByTestId("conversation-control-strip")).toBeTruthy();
            await act(async () => keyboard.emit("keyboardWillShow", 444));
            expect(screen.getByTestId("conversation-header")).toBeTruthy();
            expect(screen.getByTestId("conversation-composer-input")).toBeTruthy();
            expect(screen.getByTestId("conversation-composer-send")).toBeTruthy();
            expect(screen.queryByTestId("conversation-control-strip")).toBeNull();
            await act(async () => keyboard.emit("keyboardWillShow", 0));
            expect(screen.getByTestId("conversation-control-strip")).toBeTruthy();
            await view.unmount();
        } finally {
            keyboard.restore();
            await act(async () => {
                Dimensions.set({
                    window: { ...originalWindow },
                    screen: { ...originalScreen },
                });
            });
        }
    });

    it("refreshes one message from message.updated through the protected route without stopping audio", async () => {
        const pendingMessage = message({
            id: "msg_audio",
            text: null,
            created_at: Date.now() - 5000,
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
        currentMessages = [
            pendingMessage,
            message({
                id: "msg_2",
                text: "Second customer message",
                created_at: Date.now() - 1000,
            }),
        ];
        const server = installServer();
        const view = await render(element());
        await waitFor(() => expect(screen.getByTestId("audio-toggle-att_audio")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("audio-toggle-att_audio"));
        expect(screen.getByTestId("audio-state-att_audio").props.children).toBe("Playing");
        const messageCallsBefore = server.callsFor("GET", "/conversations/conv_1/messages").length;

        currentMessages = [
            message({
                id: "msg_audio",
                text: null,
                created_at: pendingMessage.created_at,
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
            }),
            currentMessages[1]!,
        ];
        mockEvents.current = [
            {
                id: 9,
                kind: "message.updated",
                conversationId: "conv_1",
                data: { conversation_id: "conv_1", message_id: "msg_audio" },
            },
        ];
        await view.rerender(element());
        await waitFor(() =>
            expect(screen.getByTestId("audio-transcript-text-att_audio").props.children).toBe(
                "Hi, how are you?",
            ),
        );
        expect(screen.getByTestId("audio-state-att_audio").props.children).toBe("Playing");
        expect(screen.getByTestId("audio-toggle-att_audio").props.accessibilityLabel).toBe("Pause");
        expect(screen.getByText("Second customer message")).toBeTruthy();
        expect(
            server.callsFor("GET", "/conversations/conv_1/messages").length,
        ).toBeGreaterThan(messageCallsBefore);
        await view.unmount();
    });

    it("applies the conversation route bottom safe area below the message bar", async () => {
        installServer();
        const view = await render(
            <SafeAreaInsetsContext.Provider
                value={{ top: 0, left: 0, right: 0, bottom: 24 }}
            >
                {element()}
            </SafeAreaInsetsContext.Provider>,
        );
        await waitFor(() =>
            expect(screen.getByText("First customer message")).toBeTruthy(),
        );
        expect(
            flattenedStyle(screen.getByTestId("conversation-composer-slot").props.style)
                .paddingBottom,
        ).toBe(24);
        await view.unmount();
    });
});

function replyTouchEvent(pageX: number, pageY: number) {
    const point = {
        pageX,
        pageY,
        identifier: 1,
        target: 1,
        timestamp: 1,
        locationX: pageX,
        locationY: pageY,
    };
    return {
        nativeEvent: { pageX, pageY, touches: [point], changedTouches: [point] },
    } as never;
}

async function pressSheetItem(testId: string) {
    const item = screen.getByTestId(testId);
    await fireEvent(item, "pointerDown", { nativeEvent: {} });
    await fireEvent.press(item);
}

async function longPressMessage(messageId: string) {
    const swipe = screen.getByTestId(`conversation-message-swipe-${messageId}`);
    await act(async () => {
        swipe.props.onStartShouldSetResponderCapture(replyTouchEvent(100, 300));
        await new Promise((resolve) => setTimeout(resolve, LONG_PRESS_MS + 40));
        swipe.props.onTouchEnd?.();
    });
}

async function swipeReplyMessage(messageId: string) {
    const swipe = screen.getByTestId(`conversation-message-swipe-${messageId}`);
    await act(async () => {
        swipe.props.onStartShouldSetResponderCapture(replyTouchEvent(100, 300));
        expect(swipe.props.onMoveShouldSetResponder(replyTouchEvent(113, 300))).toBe(true);
        swipe.props.onResponderGrant();
        swipe.props.onResponderMove(replyTouchEvent(168, 300));
        swipe.props.onResponderRelease();
    });
}

describe("ConversationScreen reply sheet, banner and Android back", () => {
    it("closes the sheet, then the keyboard, then exits keeping the draft and quote", async () => {
        const platformOriginal = Platform.OS;
        Object.defineProperty(Platform, "OS", { configurable: true, value: "android" });
        const keyboard = installKeyboardMock();
        const backListeners = new Set<(event: never) => boolean | null | undefined>();
        const backSpy = jest
            .spyOn(BackHandler, "addEventListener")
            .mockImplementation((_event, handler) => {
                backListeners.add(handler);
                return {
                    remove: () => {
                        backListeners.delete(handler);
                    },
                } as unknown as ReturnType<typeof BackHandler.addEventListener>;
            });
        const dismissSpy = jest.spyOn(Keyboard, "dismiss").mockImplementation(() => undefined);
        const pressBack = () => {
            let handled = false;
            for (const handler of [...backListeners]) {
                if (handler(undefined as never) === true) handled = true;
            }
            return handled;
        };
        try {
            installServer();
            currentMessages = [
                message({
                    id: "msg_replyable",
                    text: "Question for reply",
                    can_reply: true,
                } as Partial<ConversationMessage>),
            ];
            const view = await render(element());
            await waitFor(() => expect(screen.getByText("Question for reply")).toBeTruthy());
            await longPressMessage("msg_replyable");
            expect(screen.getByTestId("message-sheet")).toBeTruthy();
            await act(async () => {
                expect(pressBack()).toBe(true);
            });
            expect(screen.queryByTestId("message-sheet")).toBeNull();
            expect(dismissSpy).not.toHaveBeenCalled();
            expect(mockBack).not.toHaveBeenCalled();

            await swipeReplyMessage("msg_replyable");
            expect(screen.getByTestId("conversation-composer-reply-banner")).toBeTruthy();
            await fireEvent.changeText(
                screen.getByTestId("conversation-composer-input"),
                "Draft kept",
            );
            await act(async () => keyboard.emit("keyboardDidShow", 320));
            await act(async () => {
                expect(pressBack()).toBe(true);
            });
            expect(dismissSpy).toHaveBeenCalledTimes(1);
            expect(mockBack).not.toHaveBeenCalled();

            await act(async () => keyboard.emit("keyboardDidHide", 0));
            await act(async () => {
                expect(pressBack()).toBe(true);
            });
            expect(mockBack).toHaveBeenCalledTimes(1);
            await view.unmount();

            await render(element());
            await waitFor(() =>
                expect(screen.getByTestId("conversation-message-bubble-msg_replyable")).toBeTruthy(),
            );
            expect(screen.getByTestId("conversation-composer-input").props.value).toBe(
                "Draft kept",
            );
            expect(screen.getByTestId("conversation-composer-reply-banner")).toBeTruthy();
            expect(
                screen.getByTestId("conversation-composer-reply-banner-quote-line").props
                    .children,
            ).toContain("Question for reply");
        } finally {
            Object.defineProperty(Platform, "OS", { configurable: true, value: platformOriginal });
            keyboard.restore();
            backSpy.mockRestore();
            dismissSpy.mockRestore();
        }
    });

    it("replies and copies from the long-press sheet", async () => {
        installServer();
        mockClipboardSetString.mockClear();
        currentMessages = [
            message({
                id: "msg_sheet_actions",
                text: "Sheet source text",
                can_reply: true,
            } as Partial<ConversationMessage>),
        ];
        const view = await render(element());
        await waitFor(() => expect(screen.getByText("Sheet source text")).toBeTruthy());
        await longPressMessage("msg_sheet_actions");
        expect(screen.getByTestId("message-sheet-reply")).toBeTruthy();
        expect(screen.getByTestId("message-sheet-copy")).toBeTruthy();
        await pressSheetItem("message-sheet-reply");
        expect(screen.queryByTestId("message-sheet")).toBeNull();
        expect(screen.getByTestId("conversation-composer-reply-banner")).toBeTruthy();
        expect(screen.getByTestId("conversation-composer-context")).toBeTruthy();

        await longPressMessage("msg_sheet_actions");
        await pressSheetItem("message-sheet-copy");
        expect(mockClipboardSetString).toHaveBeenCalledWith("Sheet source text");
        expect(screen.queryByTestId("message-sheet")).toBeNull();
        await view.unmount();
    });

    it("requests focus again when replying to the same message after cancel, with the banner open and after sending", async () => {
        const server = installServer();
        server.respond(
            "POST",
            "/admin/v1/orgs/org_1/conversations/conv_1/messages",
            (call) => {
                const body = call.body as { text: string };
                return {
                    status: 200,
                    body: {
                        message: message({
                            id: "msg_sent_reply",
                            direction: "out",
                            role: "assistant",
                            origin: "human",
                            author_id: "user:usr_b",
                            author_name: "B Operator",
                            text: body.text,
                            created_at: Date.now(),
                        }),
                        outbox: {},
                        conversation: { ...currentConversation, version: 2 },
                        transferred: false,
                        repeated: false,
                        reopened: false,
                    },
                };
            },
        );
        currentMessages = [
            message({
                id: "msg_replyable",
                text: "Question for reply",
                can_reply: true,
            } as Partial<ConversationMessage>),
        ];
        const view = await render(element());
        await waitFor(() => expect(screen.getByText("Question for reply")).toBeTruthy());
        const context = () => screen.queryByTestId("conversation-composer-context");
        const input = () => screen.getByTestId("conversation-composer-input");
        const banner = () => screen.queryByTestId("conversation-composer-reply-banner");

        await swipeReplyMessage("msg_replyable");
        expect(banner()).toBeTruthy();
        expect(context()).toBeTruthy();
        await fireEvent(input(), "blur");
        expect(context()).toBeNull();
        await fireEvent.press(
            screen.getByTestId("conversation-composer-reply-banner-cancel"),
        );
        expect(banner()).toBeNull();

        await swipeReplyMessage("msg_replyable");
        expect(banner()).toBeTruthy();
        expect(context()).toBeTruthy();

        await fireEvent(input(), "blur");
        expect(context()).toBeNull();
        await swipeReplyMessage("msg_replyable");
        expect(context()).toBeTruthy();

        await fireEvent.changeText(input(), "Answer");
        await fireEvent.press(screen.getByTestId("conversation-composer-send"));
        await waitFor(() =>
            expect(
                server.callsFor("POST", "/admin/v1/orgs/org_1/conversations/conv_1/messages"),
            ).toHaveLength(1),
        );
        await waitFor(() => expect(banner()).toBeNull());
        await fireEvent(input(), "blur");
        expect(context()).toBeNull();

        await swipeReplyMessage("msg_replyable");
        expect(banner()).toBeTruthy();
        expect(context()).toBeTruthy();
        await view.unmount();
    });

    it("shows no reply action when the server omits can_reply but keeps Copy text", async () => {
        installServer();
        currentMessages = [message({ id: "msg_legacy", text: "Legacy message" })];
        const view = await render(element());
        await waitFor(() => expect(screen.getByText("Legacy message")).toBeTruthy());
        const bubble = screen.getByTestId("conversation-message-bubble-msg_legacy");
        expect(bubble.props.accessibilityActions).toBeUndefined();
        const swipe = screen.getByTestId("conversation-message-swipe-msg_legacy");
        await act(async () => {
            swipe.props.onStartShouldSetResponderCapture(replyTouchEvent(100, 300));
            expect(swipe.props.onMoveShouldSetResponder(replyTouchEvent(200, 300))).toBe(false);
        });
        await longPressMessage("msg_legacy");
        expect(screen.getByTestId("message-sheet-copy")).toBeTruthy();
        expect(screen.queryByTestId("message-sheet-reply")).toBeNull();
        expect(screen.queryByTestId("conversation-composer-reply-banner")).toBeNull();
        await view.unmount();
    });
});
