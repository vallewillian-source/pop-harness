import "../../../markdown/testEsm";

const mockSessionState = { canWrite: true, role: "operator" };
const mockPush = jest.fn();
const mockReplace = jest.fn();
const mockBack = jest.fn();
const mockCanGoBack = { current: false };
const mockResetInternalUnread = jest.fn();
const mockClipboardSetString = jest.fn(async (_value: string) => true);
let mockEvents: import("@console/api/events").OrgEvent[] = [];

jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("@console/api/internalChat", () => ({
    listInternalConversations: jest.fn(),
    listInternalMessages: jest.fn(),
    markInternalRead: jest.fn(),
    sendInternalMessage: jest.fn(),
    listOrganizationMembers: jest.fn(),
    addInternalParticipants: jest.fn(),
    removeInternalParticipant: jest.fn(),
    leaveInternalConversation: jest.fn(),
    createInternalConversation: jest.fn(),
}));
jest.mock("@console/api/structure", () => ({
    listStructure: jest.fn(),
}));
jest.mock("expo-document-picker", () => ({
    getDocumentAsync: jest.fn(),
}));
jest.mock("expo-clipboard", () => ({
    setStringAsync: (value: string) => mockClipboardSetString(value),
}));
const mockUploadInternalAttachment = jest.fn();
jest.mock("../../messaging/attachmentUpload", () => ({
    uploadInternalAttachment: (...args: unknown[]) => mockUploadInternalAttachment(...args),
    uploadConversationAttachment: jest.fn(),
}));
jest.mock("expo-router", () => ({
    useRouter: () => ({
        push: mockPush,
        replace: mockReplace,
        back: mockBack,
        canGoBack: () => mockCanGoBack.current,
    }),
}));
jest.mock("../../../session", () => ({
    useSession: () => ({
        session: {
            token: "poph_test",
            scope: "org",
            kind: "human",
            role: mockSessionState.role,
            level: "write",
            orgs: [
                {
                    id: "org_1",
                    name: "Aurora Clinic",
                    slug: "aurora",
                    status: "active",
                    external_tenant_id: "tenant_a",
                    config: {},
                    created_at: 1,
                    updated_at: 1,
                    version: 1,
                },
            ],
            user: {
                id: "me",
                email: "marina@example.com",
                display_name: "Marina Souza",
                organizations: [],
            },
        },
        canWrite: mockSessionState.canWrite,
    }),
}));
jest.mock("../../../shell", () => ({
    useOrgEventsContext: () => ({
        events: mockEvents,
        status: "open",
        reconnect: jest.fn(),
        openGeneration: 1,
        resetInternalUnread: mockResetInternalUnread,
    }),
}));

import "../../../ui/testMocks";
import type { ReactElement } from "react";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import * as DocumentPicker from "expo-document-picker";
import { FlatList } from "react-native";
import { SafeAreaInsetsContext } from "react-native-safe-area-context";
import { ApiError } from "@console/api/client";
import type { OrgEvent } from "@console/api/events";
import {
    listInternalConversations,
    listInternalMessages,
    listOrganizationMembers,
    markInternalRead,
    sendInternalMessage,
} from "@console/api/internalChat";
import { listStructure } from "@console/api/structure";
import { clearComposerDraft } from "../../conversation/composer/composerState";
import { LONG_PRESS_MS } from "../../conversation/reply/SwipeToReply";
import { I18nProvider, setLocale, translate } from "../../../i18n";
import { darkTokens, ThemeProvider } from "../../../theme";
import { flattenedStyle, positiveBorderWidths } from "../../../ui/testStyles";
import { InternalInboxProvider } from "../InternalInboxProvider";
import { conversation, message, NOW } from "../list/testFixtures";
import { InternalThreadScreen } from "./InternalThreadScreen";

const listConversationsMock = listInternalConversations as jest.Mock;
const listMessagesMock = listInternalMessages as jest.Mock;
const markReadMock = markInternalRead as jest.Mock;
const sendMock = sendInternalMessage as jest.Mock;
const membersMock = listOrganizationMembers as jest.Mock;
const structureMock = listStructure as jest.Mock;
const getDocumentAsync = DocumentPicker.getDocumentAsync as jest.Mock;

const DIRECT = conversation({
    id: "conv_d",
    unread: 2,
    event_seq: 5,
    last_message: {
        id: "msg_3",
        author_id: "user:me",
        author_name: "Marina Souza",
        text: "Yes, I can.",
        created_at: NOW + 3,
    },
});

const GROUP = conversation({
    id: "conv_g",
    title: "Reception shift",
    type: "group",
    event_seq: 5,
    participants: [
        { actor_id: "user:me", role: "creator", added_at: NOW },
        { actor_id: "user:leo", role: "member", added_at: NOW + 1 },
    ],
    last_message_at: NOW + 2,
    updated_at: NOW + 2,
});

const MEMBERS = [
    {
        department_id: "dep_1",
        actor_ids: ["user:me", "user:leo", "user:bia"],
        actors: [
            { actor_id: "user:leo", display_name: "Leo Mendes" },
            { actor_id: "user:bia", display_name: "Bia Costa" },
        ],
    },
];

function wrap(conversationId: string, bottomInset?: number): ReactElement {
    const content = (
        <ThemeProvider>
            <I18nProvider>
                <InternalInboxProvider orgId="org_1" conversationId={conversationId}>
                    <InternalThreadScreen />
                </InternalInboxProvider>
            </I18nProvider>
        </ThemeProvider>
    );
    if (bottomInset === undefined) return content;
    return (
        <SafeAreaInsetsContext.Provider
            value={{ top: 0, left: 0, right: 0, bottom: bottomInset }}
        >
            {content}
        </SafeAreaInsetsContext.Provider>
    );
}

async function build(conversationId: string, bottomInset?: number) {
    return render(wrap(conversationId, bottomInset));
}

beforeEach(() => {
    setLocale("en-US");
    clearComposerDraft("internal:conv_d");
    clearComposerDraft("internal:conv_g");
    mockClipboardSetString.mockReset();
    mockClipboardSetString.mockResolvedValue(true);
    mockSessionState.canWrite = true;
    mockPush.mockReset();
    mockReplace.mockReset();
    mockBack.mockReset();
    mockCanGoBack.current = false;
    mockResetInternalUnread.mockReset();
    mockEvents = [];
    listConversationsMock.mockReset();
    listConversationsMock.mockResolvedValue({ items: [DIRECT], next_cursor: null });
    listMessagesMock.mockReset();
    listMessagesMock.mockResolvedValue({ items: [], next_cursor: null });
    markReadMock.mockReset();
    markReadMock.mockResolvedValue({
        conversation_id: "conv_d",
        actor_id: "user:me",
        last_read_message_id: null,
        updated_at: NOW,
    });
    sendMock.mockReset();
    getDocumentAsync.mockReset();
    mockUploadInternalAttachment.mockReset();
    membersMock.mockReset();
    membersMock.mockResolvedValue(MEMBERS);
    structureMock.mockReset();
    structureMock.mockResolvedValue([
        {
            id: "dep_1",
            org_id: "org_1",
            name: "Reception",
            description: "",
            status: "active",
            created_at: 1,
            updated_at: 1,
            version: 1,
        },
    ]);
});

afterEach(() => {
    setLocale("en-US");
});

describe("InternalThreadScreen", () => {
    it("keeps taps in the timeline so the first swipe works while the composer is focused", async () => {
        listMessagesMock.mockResolvedValueOnce({
            items: [message({ id: "msg_1", text: "Swipe me", can_reply: true })],
            next_cursor: null,
        });
        await build("conv_d");
        await waitFor(() => expect(screen.getByText("Swipe me")).toBeTruthy());
        expect(
            screen.getByTestId("internal-thread-timeline").props.keyboardShouldPersistTaps,
        ).toBe("always");
    });

    it("shows the history, marks it read on open and receives a live message", async () => {
        const messages = [
            message({ id: "msg_1", text: "Can you cover the 16h shift?", created_at: NOW + 1 }),
            message({ id: "msg_2", text: "Please confirm", created_at: NOW + 2 }),
            message({
                id: "msg_3",
                author_id: "user:me",
                author_name: "Marina Souza",
                text: "Yes, I can.",
                created_at: NOW + 3,
            }),
        ];
        listMessagesMock.mockResolvedValueOnce({ items: messages, next_cursor: null });
        const view = await build("conv_d");

        await waitFor(() => expect(screen.getByText("Yes, I can.")).toBeTruthy());
        expect(screen.getByTestId("internal-thread-title").props.children).toBe("Leo Mendes");
        expect(screen.getByText("Can you cover the 16h shift?")).toBeTruthy();
        expect(screen.getByText("Please confirm")).toBeTruthy();
        expect(screen.getByText("YOU")).toBeTruthy();
        expect(screen.getByText("Marina Souza, Leo Mendes · 2 participants")).toBeTruthy();
        const header = screen.getByTestId("internal-thread-header");
        expect(flattenedStyle(header.props.style).minHeight).toBe(56);
        expect(flattenedStyle(header.props.style).backgroundColor).toBe(
            darkTokens.popSurfacePanel,
        );
        expect(positiveBorderWidths(header.props.style)).toEqual([]);
        const title = screen.getByTestId("internal-thread-title");
        expect(flattenedStyle(title.props.style).fontSize).toBe(15);
        expect(flattenedStyle(title.props.style).lineHeight).toBe(20);
        expect(flattenedStyle(screen.getByTestId("internal-thread-summary").props.style).lineHeight).toBe(
            16,
        );
        const bar = screen.getByTestId("internal-composer");
        expect(flattenedStyle(bar.props.style).minHeight).toBeLessThanOrEqual(56);
        expect(screen.getByTestId("internal-composer-input").props.placeholder).toBe(
            "Internal message…",
        );
        expect(screen.getByTestId("internal-unread-divider")).toBeTruthy();
        expect(screen.getByText("NEW MESSAGES · 2")).toBeTruthy();
        const inbound = screen.getByTestId("internal-message-msg_1");
        expect(positiveBorderWidths(inbound.props.style)).toEqual([]);
        expect(flattenedStyle(inbound.props.style).backgroundColor).toBe(
            darkTokens.popSurfaceCard,
        );
        const own = screen.getByTestId("internal-message-msg_3");
        expect(positiveBorderWidths(own.props.style)).toEqual([]);
        expect(flattenedStyle(own.props.style).backgroundColor).toBe(darkTokens.popSuccessSoft);

        await waitFor(() =>
            expect(markReadMock).toHaveBeenCalledWith("org_1", "conv_d", "msg_3"),
        );
        await waitFor(() =>
            expect(mockResetInternalUnread).toHaveBeenCalledWith("conv_d"),
        );
        expect(screen.getByTestId("internal-thread-mark-read")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("internal-thread-mark-read"));
        await waitFor(() => expect(markReadMock).toHaveBeenCalledTimes(2));
        expect(screen.queryByTestId("internal-thread-mark-read")).toBeNull();

        const live = message({
            id: "msg_4",
            text: "Live from the team",
            created_at: NOW + 10,
        });
        listMessagesMock.mockResolvedValue({ items: [...messages, live], next_cursor: null });
        mockEvents = [
            {
                id: 6,
                kind: "message.created",
                conversationId: "conv_d",
                data: {
                    channel: "internal",
                    author_id: "user:leo",
                    author_name: "Leo Mendes",
                },
            },
        ];
        await view.rerender(wrap("conv_d"));
        expect(await screen.findByText("Live from the team")).toBeTruthy();
        await waitFor(() =>
            expect(markReadMock).toHaveBeenCalledWith("org_1", "conv_d", "msg_4"),
        );
    });

    it("sends an optimistic message and retries it after a failure", async () => {
        await build("conv_d");
        await waitFor(() => expect(screen.getByTestId("internal-composer-input")).toBeTruthy());
        await fireEvent.changeText(screen.getByTestId("internal-composer-input"), "On my way");

        let rejectSend: (error: unknown) => void = () => undefined;
        sendMock.mockImplementationOnce(
            () =>
                new Promise((_, reject) => {
                    rejectSend = reject;
                }),
        );
        await fireEvent.press(screen.getByTestId("internal-send"));
        await waitFor(() => expect(screen.getByText("On my way")).toBeTruthy());
        expect(screen.getByText("Sending…")).toBeTruthy();
        expect(screen.getByTestId("internal-composer-input").props.value).toBe("");

        await act(async () => {
            rejectSend(new Error("offline"));
        });
        expect(await screen.findByTestId("internal-composer-error")).toBeTruthy();
        expect(screen.getByText("Could not send the message.")).toBeTruthy();
        expect(screen.getByTestId("internal-outgoing-retry-out:0")).toBeTruthy();

        sendMock.mockResolvedValueOnce(
            message({
                id: "msg_sent",
                author_id: "user:me",
                author_name: "Marina Souza",
                text: "On my way",
                created_at: NOW + 9,
            }),
        );
        await fireEvent.press(screen.getByTestId("internal-outgoing-retry-out:0"));
        await waitFor(() =>
            expect(screen.getByTestId("internal-message-msg_sent")).toBeTruthy(),
        );
        await waitFor(() =>
            expect(screen.queryByTestId("internal-composer-error")).toBeNull(),
        );
        expect(screen.queryByTestId("internal-outgoing-out:0")).toBeNull();
        expect(sendMock).toHaveBeenCalledTimes(2);
        expect(sendMock).toHaveBeenLastCalledWith("org_1", "conv_d", "On my way");
    });

    it("shows a participant change from the feed as a system event", async () => {
        listConversationsMock.mockResolvedValue({ items: [GROUP], next_cursor: null });
        const view = await build("conv_g");
        await waitFor(() => expect(screen.getByTestId("internal-thread-title")).toBeTruthy());
        expect(screen.getByTestId("internal-thread-title").props.children).toBe(
            "Reception shift",
        );
        mockEvents = [
            {
                id: 6,
                kind: "conversation.updated",
                conversationId: "conv_g",
                data: {
                    channel: "internal",
                    actor_id: "user:leo",
                    participants: ["user:me", "user:leo", "user:bia"],
                },
            },
        ];
        await view.rerender(wrap("conv_g"));
        expect(
            await screen.findByText("Leo Mendes added Bia Costa to the group"),
        ).toBeTruthy();
    });

    it("shows the unavailable state and returns to the list", async () => {
        listConversationsMock.mockResolvedValue({ items: [], next_cursor: null });
        await build("conv_missing");
        expect(await screen.findByText("Conversation unavailable")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("internal-not-found-back"));
        expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/internal");
    });

    it("shows the history error and retries loading messages", async () => {
        listMessagesMock.mockRejectedValueOnce(new Error("offline"));
        await build("conv_d");
        expect(await screen.findByText("Could not load the internal chat")).toBeTruthy();
        listMessagesMock.mockResolvedValueOnce({
            items: [message({ id: "msg_1", text: "Back online" })],
            next_cursor: null,
        });
        await fireEvent.press(screen.getByTestId("internal-thread-retry"));
        expect(await screen.findByText("Back online")).toBeTruthy();
    });

    it("hides mark as read when the conversation was already read", async () => {
        listConversationsMock.mockResolvedValue({ items: [GROUP], next_cursor: null });
        listMessagesMock.mockResolvedValue({
            items: [message({ id: "msg_1", text: "Already seen" })],
            next_cursor: null,
        });
        await build("conv_g");
        expect(await screen.findByText("Already seen")).toBeTruthy();
        expect(screen.queryByTestId("internal-thread-mark-read")).toBeNull();
    });

    it("shows the mark-read error in place of the second line and lets the user retry", async () => {
        const messages = [message({ id: "msg_1", text: "Please confirm", created_at: NOW + 1 })];
        listMessagesMock.mockResolvedValue({ items: messages, next_cursor: null });
        await build("conv_d");
        await waitFor(() => expect(screen.getByTestId("internal-thread-mark-read")).toBeTruthy());
        await waitFor(() =>
            expect(markReadMock).toHaveBeenCalledWith("org_1", "conv_d", "msg_1"),
        );
        markReadMock.mockRejectedValueOnce(new Error("offline"));
        await fireEvent.press(screen.getByTestId("internal-thread-mark-read"));
        expect(await screen.findByTestId("internal-thread-read-error")).toBeTruthy();
        expect(screen.getByText("Could not mark as read.")).toBeTruthy();
        expect(screen.queryByTestId("internal-thread-summary")).toBeNull();
        expect(await screen.findByTestId("internal-thread-mark-read")).toBeTruthy();
    });

    it("opens the participants panel from the header details icon", async () => {
        listConversationsMock.mockResolvedValue({ items: [GROUP], next_cursor: null });
        await build("conv_g");
        await waitFor(() => expect(screen.getByTestId("internal-thread-participants")).toBeTruthy());
        expect(screen.getByTestId("internal-thread-participants").props.accessibilityLabel).toBe(
            "Participants",
        );
        await fireEvent.press(screen.getByTestId("internal-thread-participants"));
        expect(await screen.findByTestId("internal-participants-sheet")).toBeTruthy();
    });

    it("shows the read-only notice without a field when the profile cannot write", async () => {
        mockSessionState.canWrite = false;
        await build("conv_d");
        expect(
            await screen.findByText(
                "Your profile reads the internal conversations, without sending messages.",
            ),
        ).toBeTruthy();
        expect(screen.getByTestId("internal-composer-readonly")).toBeTruthy();
        expect(screen.queryByTestId("internal-composer-input")).toBeNull();
        expect(screen.queryByTestId("internal-send")).toBeNull();
    });

    it("picks and uploads a file to the internal conversation", async () => {
        getDocumentAsync.mockResolvedValue({
            canceled: false,
            assets: [
                {
                    name: "note.pdf",
                    size: 1024,
                    mimeType: "application/pdf",
                    uri: "content://documents/note.pdf",
                    lastModified: 1,
                },
            ],
        });
        mockUploadInternalAttachment.mockResolvedValue(
            message({
                id: "int_file",
                author_id: "user:me",
                author_name: "Marina Souza",
                text: "File caption",
                created_at: NOW + 10,
            }),
        );
        await build("conv_d");
        await waitFor(() => expect(screen.getByTestId("internal-composer-input")).toBeTruthy());
        expect(screen.getByTestId("internal-composer-attach").props.accessibilityLabel).toBe(
            "Attach file",
        );
        await fireEvent.changeText(screen.getByTestId("internal-composer-input"), "File caption");
        await fireEvent.press(screen.getByTestId("internal-composer-attach"));
        await waitFor(() => expect(screen.getByText("note.pdf")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("internal-send"));
        await waitFor(() => expect(mockUploadInternalAttachment).toHaveBeenCalledTimes(1));
        expect(mockUploadInternalAttachment).toHaveBeenCalledWith(
            expect.objectContaining({
                orgId: "org_1",
                conversationId: "conv_d",
                file: expect.objectContaining({ name: "note.pdf" }),
                clientMessageId: expect.stringMatching(/^cmsg_/),
                caption: "File caption",
            }),
        );
        await waitFor(() => expect(screen.getByTestId("internal-message-int_file")).toBeTruthy());
        expect(sendMock).not.toHaveBeenCalled();
        await waitFor(() => expect(screen.queryByText("note.pdf")).toBeNull());
        expect(screen.getByTestId("internal-composer-input").props.value).toBe("");
    });

    it("pads the bottom with the route safe area inset", async () => {
        await build("conv_d", 24);
        await waitFor(() => expect(screen.getByTestId("internal-thread-screen")).toBeTruthy());
        expect(
            flattenedStyle(screen.getByTestId("internal-thread-screen").props.style).paddingBottom,
        ).toBe(24);
        expect(flattenedStyle(screen.getByTestId("internal-thread-screen").props.style).paddingTop).toBeUndefined();
    });

    it("keeps the header with the back arrow while loading", async () => {
        let resolveList: (value: unknown) => void = () => undefined;
        listConversationsMock.mockImplementationOnce(
            () =>
                new Promise((resolve) => {
                    resolveList = resolve;
                }),
        );
        await build("conv_d");
        expect(screen.getByTestId("internal-thread-loading")).toBeTruthy();
        const back = screen.getByTestId("internal-thread-back");
        expect(back.props.accessibilityLabel).toBe("Back to conversations");
        expect(flattenedStyle(back.props.style).width).toBe(44);
        await act(async () => {
            resolveList({ items: [DIRECT], next_cursor: null });
        });
    });

    it("returns to the origin list when history exists instead of replacing the internal list", async () => {
        mockCanGoBack.current = true;
        const view = await build("conv_d");
        await waitFor(() => expect(screen.getByTestId("internal-thread-screen")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("internal-thread-back"));
        expect(mockBack).toHaveBeenCalledTimes(1);
        expect(mockReplace).not.toHaveBeenCalledWith("/orgs/org_1/internal");
        await view.unmount();
    });

    it("keeps the header with the back arrow on error and denied states", async () => {
        listConversationsMock.mockRejectedValueOnce(new Error("offline"));
        const failed = await build("conv_d");
        expect(await screen.findByTestId("internal-thread-error")).toBeTruthy();
        expect(screen.getByTestId("internal-thread-back")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("internal-thread-back"));
        expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/internal");
        await failed.unmount();
        mockReplace.mockReset();
        listConversationsMock.mockRejectedValueOnce(new ApiError(403, "forbidden", "no"));
        await build("conv_d");
        expect(await screen.findByTestId("internal-thread-denied")).toBeTruthy();
        expect(screen.getByTestId("internal-thread-back")).toBeTruthy();
    });

    it("shows every media attachment and the quote inside the internal bubble without reactions", async () => {
        const items = [
            message({
                id: "msg_img",
                text: "",
                created_at: NOW + 1,
                can_reply: true,
                attachments: [
                    {
                        id: "att_img",
                        name: "etiqueta.png",
                        mime: "image/png",
                        size_bytes: 1200,
                        url: null,
                        kind: "image",
                        media_state: "ready",
                    },
                ],
            }),
            message({
                id: "msg_audio",
                text: "",
                created_at: NOW + 2,
                can_reply: true,
                attachments: [
                    {
                        id: "att_audio",
                        name: "nota.ogg",
                        mime: "audio/ogg",
                        size_bytes: 1200,
                        url: null,
                        kind: "audio",
                        media_state: "ready",
                        voice: true,
                        duration_ms: 32_000,
                        transcription_status: "ok",
                        transcription_text: "Oi, equipe.",
                    },
                ],
            }),
            message({
                id: "msg_video",
                text: "Video caption",
                created_at: NOW + 3,
                can_reply: true,
                attachments: [
                    {
                        id: "att_vid",
                        name: "demo.mp4",
                        mime: "video/mp4",
                        size_bytes: 4096,
                        url: null,
                        kind: "video",
                        media_state: "ready",
                    },
                ],
            }),
            message({
                id: "msg_doc",
                text: "",
                created_at: NOW + 4,
                can_reply: true,
                attachments: [
                    {
                        id: "att_doc",
                        name: "pedido.pdf",
                        mime: "application/pdf",
                        size_bytes: 2048,
                        url: null,
                        kind: "document",
                        media_state: "ready",
                    },
                ],
            }),
            message({
                id: "msg_pending",
                text: "",
                created_at: NOW + 5,
                can_reply: true,
                attachments: [
                    {
                        id: "att_pending",
                        name: "novo.pdf",
                        mime: "application/pdf",
                        size_bytes: 100,
                        url: null,
                        kind: "document",
                        media_state: "pending",
                    },
                ],
            }),
            message({
                id: "msg_own",
                author_id: "user:me",
                author_name: "Marina Souza",
                text: "Can reprint on printer 2.",
                created_at: NOW + 6,
                can_reply: true,
                reply: {
                    message_id: "msg_img",
                    state: "linked",
                    author: {
                        kind: "member",
                        id: "user:leo",
                        name: "Leo Mendes",
                        participant_number: null,
                    },
                    kind: "image",
                    text: null,
                    duration_ms: null,
                    file_name: null,
                    protected: false,
                    thumbnail: { mime: "image/jpeg", data: "Zm9v" },
                    delivery: null,
                },
            }),
            message({
                id: "msg_own_photo",
                author_id: "user:me",
                author_name: "Marina Souza",
                text: "",
                created_at: NOW + 7,
                can_reply: true,
                attachments: [
                    {
                        id: "att_photo2",
                        name: "foto.png",
                        mime: "image/png",
                        size_bytes: 2048,
                        url: null,
                        kind: "image",
                        media_state: "ready",
                    },
                ],
                reply: {
                    message_id: "msg_img",
                    state: "linked",
                    author: {
                        kind: "member",
                        id: "user:leo",
                        name: "Leo Mendes",
                        participant_number: null,
                    },
                    kind: "image",
                    text: "Is this it?",
                    duration_ms: null,
                    file_name: null,
                    protected: false,
                    thumbnail: { mime: "image/jpeg", data: "Zm9v" },
                    delivery: null,
                },
            }),
        ];
        listMessagesMock.mockResolvedValue({ items, next_cursor: null });
        await build("conv_d");
        await waitFor(() =>
            expect(screen.getByText("Can reprint on printer 2.")).toBeTruthy(),
        );
        expect(
            hasAncestor(
                screen.getByTestId("attachment-image-card-att_img"),
                "internal-message-msg_img",
            ),
        ).toBe(true);
        expect(screen.getByTestId("attachment-audio-att_audio")).toBeTruthy();
        expect(screen.getByTestId("attachment-file-att_vid")).toBeTruthy();
        expect(screen.getByTestId("attachment-file-att_doc")).toBeTruthy();
        expect(screen.getByTestId("attachment-pending-att_pending")).toBeTruthy();
        const quote = screen.getByTestId("internal-message-quote-msg_own");
        expect(hasAncestor(quote, "internal-message-msg_own")).toBe(true);
        expect(quote.props.accessibilityLabel).toBe(
            "In reply to Leo Mendes: Photo. Go to the original message",
        );
        expect(screen.getByTestId("internal-message-quote-msg_own-thumbnail")).toBeTruthy();
        const photoQuote = screen.getByTestId("internal-message-quote-msg_own_photo");
        expect(flattenedStyle(photoQuote.props.style)).toMatchObject({
            marginLeft: 4,
            marginRight: 4,
            marginBottom: 2,
        });
        expect(
            flattenedStyle(
                screen.getByTestId("attachment-image-card-att_photo2").props.style,
            ).width,
        ).toBe(240);
        expect(allTestIds().some((id) => id.startsWith("reaction-pill"))).toBe(false);
    });

    it("keeps colleagues on the left and you on the right in a group conversation", async () => {
        listConversationsMock.mockResolvedValue({ items: [GROUP], next_cursor: null });
        const items = [
            message({
                id: "g1",
                text: "Who opens the store?",
                created_at: NOW + 1,
                can_reply: true,
            }),
            message({
                id: "g2",
                author_id: "user:bia",
                author_name: "Bia Costa",
                text: "I will open.",
                created_at: NOW + 2,
                can_reply: true,
                reply: {
                    message_id: "g1",
                    state: "linked",
                    author: {
                        kind: "member",
                        id: "user:leo",
                        name: "Leo Mendes",
                        participant_number: null,
                    },
                    kind: "text",
                    text: "Who opens the store?",
                    duration_ms: null,
                    file_name: null,
                    protected: false,
                    thumbnail: null,
                    delivery: null,
                },
            }),
            message({
                id: "g3",
                author_id: "user:me",
                author_name: "Marina Souza",
                text: "And I will close 👍",
                created_at: NOW + 3,
                can_reply: true,
                reply: {
                    message_id: "g2",
                    state: "linked",
                    author: {
                        kind: "member",
                        id: "user:bia",
                        name: "Bia Costa",
                        participant_number: null,
                    },
                    kind: "text",
                    text: "I will open.",
                    duration_ms: null,
                    file_name: null,
                    protected: false,
                    thumbnail: null,
                    delivery: null,
                },
            }),
            message({
                id: "g4",
                author_id: "user:me",
                author_name: "Marina Souza",
                text: "Agreed.",
                created_at: NOW + 4,
                can_reply: true,
                reply: {
                    message_id: "g3",
                    state: "linked",
                    author: {
                        kind: "member",
                        id: "user:me",
                        name: "Marina Souza",
                        participant_number: null,
                    },
                    kind: "text",
                    text: "And I will close 👍",
                    duration_ms: null,
                    file_name: null,
                    protected: false,
                    thumbnail: null,
                    delivery: null,
                },
            }),
        ];
        listMessagesMock.mockResolvedValue({ items, next_cursor: null });
        await build("conv_g");
        await waitFor(() => expect(screen.getByText("Agreed.")).toBeTruthy());
        expect(
            flattenedStyle(screen.getByTestId("internal-message-row-g1").props.style)
                .justifyContent,
        ).toBe("flex-start");
        expect(
            flattenedStyle(screen.getByTestId("internal-message-row-g3").props.style)
                .justifyContent,
        ).toBe("flex-end");
        expect(
            screen.getByTestId("internal-message-quote-g2").props.accessibilityLabel,
        ).toBe("In reply to Leo Mendes: Who opens the store?. Go to the original message");
        expect(
            screen.getByTestId("internal-message-quote-g3").props.accessibilityLabel,
        ).toBe("In reply to Bia Costa: I will open.. Go to the original message");
        expect(
            screen.getByTestId("internal-message-quote-g4").props.accessibilityLabel,
        ).toBe("In reply to You: And I will close 👍. Go to the original message");
    });

    it("replies by swipe and sheet, copies text and sends quoting the original", async () => {
        const origin = message({
            id: "msg_origin",
            text: "Question for the team",
            created_at: NOW + 1,
            can_reply: true,
        });
        const replied = message({
            id: "msg_sent",
            author_id: "user:me",
            author_name: "Marina Souza",
            text: "Answer text",
            created_at: NOW + 9,
            can_reply: true,
            reply: {
                message_id: "msg_origin",
                state: "linked",
                author: {
                    kind: "member",
                    id: "user:leo",
                    name: "Leo Mendes",
                    participant_number: null,
                },
                kind: "text",
                text: "Question for the team",
                duration_ms: null,
                file_name: null,
                protected: false,
                thumbnail: null,
                delivery: null,
            },
        });
        listMessagesMock.mockResolvedValue({ items: [origin], next_cursor: null });
        await build("conv_d");
        await waitFor(() => expect(screen.getByText("Question for the team")).toBeTruthy());
        const bubble = screen.getByTestId("internal-message-msg_origin");
        expect(bubble.props.accessibilityActions).toEqual([{ name: "reply", label: "Reply" }]);
        await act(async () => {
            bubble.props.onAccessibilityAction({ nativeEvent: { actionName: "reply" } });
        });
        expect(screen.getByTestId("internal-composer-reply-banner")).toBeTruthy();
        expect(
            screen.getByTestId("internal-composer-reply-banner-quote").props.accessibilityLabel,
        ).toBe("In reply to Leo Mendes: Question for the team. Go to the original message");
        await fireEvent.press(screen.getByTestId("internal-composer-reply-banner-cancel"));
        expect(screen.queryByTestId("internal-composer-reply-banner")).toBeNull();

        await swipeMessage("msg_origin");
        expect(screen.getByTestId("internal-composer-reply-banner")).toBeTruthy();
        await fireEvent.changeText(screen.getByTestId("internal-composer-input"), "Answer text");
        await fireEvent.press(screen.getByTestId("internal-composer-reply-banner-cancel"));
        expect(screen.queryByTestId("internal-composer-reply-banner")).toBeNull();
        expect(screen.getByTestId("internal-composer-input").props.value).toBe("Answer text");

        await longPressMessage("msg_origin");
        expect(screen.getByTestId("message-sheet")).toBeTruthy();
        expect(screen.getByTestId("message-sheet-reply")).toBeTruthy();
        await pressSheetItem("message-sheet-copy");
        expect(mockClipboardSetString).toHaveBeenCalledWith("Question for the team");
        expect(screen.queryByTestId("message-sheet")).toBeNull();
        expect(screen.queryByTestId("internal-composer-reply-banner")).toBeNull();

        await longPressMessage("msg_origin");
        await pressSheetItem("message-sheet-reply");
        expect(screen.queryByTestId("message-sheet")).toBeNull();
        expect(screen.getByTestId("internal-composer-reply-banner")).toBeTruthy();

        let resolveSend: (value: unknown) => void = () => undefined;
        sendMock.mockImplementationOnce(
            () =>
                new Promise((resolve) => {
                    resolveSend = resolve;
                }),
        );
        await fireEvent.press(screen.getByTestId("internal-send"));
        await waitFor(() =>
            expect(screen.getByTestId("internal-outgoing-out:0")).toBeTruthy(),
        );
        expect(screen.getByTestId("internal-outgoing-quote-out:0")).toBeTruthy();
        expect(
            screen.getByTestId("internal-outgoing-quote-out:0").props.accessibilityLabel,
        ).toBe("In reply to Leo Mendes: Question for the team. Go to the original message");
        expect(sendMock).toHaveBeenCalledWith(
            "org_1",
            "conv_d",
            "Answer text",
            "msg_origin",
        );
        await act(async () => {
            resolveSend(replied);
        });
        await waitFor(() =>
            expect(screen.getByTestId("internal-message-msg_sent")).toBeTruthy(),
        );
        expect(screen.queryByTestId("internal-composer-reply-banner")).toBeNull();
        expect(screen.getByTestId("internal-composer-input").props.value).toBe("");
    });

    it("requests focus again when replying to the same message twice", async () => {
        const origin = message({
            id: "msg_origin",
            text: "Question for the team",
            created_at: NOW + 1,
            can_reply: true,
        });
        listMessagesMock.mockResolvedValue({ items: [origin], next_cursor: null });
        await build("conv_d");
        await waitFor(() => expect(screen.getByText("Question for the team")).toBeTruthy());
        const focused = () =>
            screen.getByTestId("internal-composer-input").props.scrollEnabled === true;
        const input = () => screen.getByTestId("internal-composer-input");

        await swipeMessage("msg_origin");
        expect(screen.getByTestId("internal-composer-reply-banner")).toBeTruthy();
        expect(focused()).toBe(true);
        await fireEvent(input(), "blur");
        expect(focused()).toBe(false);
        await fireEvent.press(screen.getByTestId("internal-composer-reply-banner-cancel"));
        expect(screen.queryByTestId("internal-composer-reply-banner")).toBeNull();

        await swipeMessage("msg_origin");
        expect(screen.getByTestId("internal-composer-reply-banner")).toBeTruthy();
        expect(focused()).toBe(true);

        await fireEvent(input(), "blur");
        expect(focused()).toBe(false);
        await swipeMessage("msg_origin");
        expect(focused()).toBe(true);
    });

    it("jumps from the internal quote to the original and warns when it is gone", async () => {
        const scroll = spyFlatListScroll();
        try {
            const items = [
                message({
                    id: "msg_orig",
                    text: "Original question",
                    created_at: NOW + 1,
                    can_reply: true,
                }),
                message({
                    id: "msg_reply",
                    author_id: "user:me",
                    author_name: "Marina Souza",
                    text: "Reply with quote",
                    created_at: NOW + 2,
                    can_reply: true,
                    reply: {
                        message_id: "msg_orig",
                        state: "linked",
                        author: {
                            kind: "member",
                            id: "user:leo",
                            name: "Leo Mendes",
                            participant_number: null,
                        },
                        kind: "text",
                        text: "Original question",
                        duration_ms: null,
                        file_name: null,
                        protected: false,
                        thumbnail: null,
                        delivery: null,
                    },
                }),
                message({
                    id: "msg_gone",
                    author_id: "user:me",
                    author_name: "Marina Souza",
                    text: "Reply to gone",
                    created_at: NOW + 3,
                    can_reply: true,
                    reply: {
                        message_id: null,
                        state: "missing",
                        author: {
                            kind: "member",
                            id: "user:leo",
                            name: "Leo Mendes",
                            participant_number: null,
                        },
                        kind: "text",
                        text: "Gone",
                        duration_ms: null,
                        file_name: null,
                        protected: false,
                        thumbnail: null,
                        delivery: null,
                    },
                }),
            ];
            listMessagesMock.mockResolvedValue({ items, next_cursor: null });
            await build("conv_d");
            await waitFor(() => expect(screen.getByText("Reply to gone")).toBeTruthy());
            const data = screen.getByTestId("internal-thread-timeline").props.data as Array<{
                kind: string;
                message?: { id: string };
            }>;
            const index = data.findIndex(
                (row) => row.kind === "message" && row.message?.id === "msg_orig",
            );
            expect(index).toBeGreaterThanOrEqual(0);
            await fireEvent.press(screen.getByTestId("internal-message-quote-msg_reply"));
            expect(scroll.scrollToIndex).toHaveBeenCalledWith({
                index,
                animated: true,
                viewPosition: 0.5,
            });
            const highlight = screen.getByTestId("internal-message-highlight-msg_orig");
            expect(flattenedStyle(highlight.props.style)).toMatchObject({
                position: "absolute",
                top: -6,
                bottom: -6,
                left: -8,
                right: -8,
                borderRadius: 14,
                backgroundColor: darkTokens.popAccentSoft,
            });
            await fireEvent.press(screen.getByTestId("internal-message-quote-msg_gone"));
            expect(screen.getByTestId("internal-reply-notice")).toBeTruthy();
            expect(screen.getByText(translate("conversation.reply.missing"))).toBeTruthy();
        } finally {
            scroll.scrollToIndex.mockRestore();
            scroll.scrollToOffset.mockRestore();
        }
    });

    it("keeps the draft and the reply per conversation when switching", async () => {
        listConversationsMock.mockResolvedValue({ items: [DIRECT, GROUP], next_cursor: null });
        listMessagesMock.mockImplementation(async (_org: string, id: string, cursor: string | null) => {
            if (cursor !== null) return { items: [], next_cursor: null };
            if (id === "conv_d") {
                return {
                    items: [
                        message({
                            id: "msg_d1",
                            text: "Question for Leo",
                            created_at: NOW + 1,
                            can_reply: true,
                        }),
                    ],
                    next_cursor: null,
                };
            }
            return {
                items: [
                    message({
                        id: "msg_g1",
                        conversation_id: "conv_g",
                        author_id: "user:bia",
                        author_name: "Bia Costa",
                        text: "Hello group",
                        created_at: NOW + 2,
                        can_reply: true,
                    }),
                ],
                next_cursor: null,
            };
        });
        const view = await build("conv_d");
        await waitFor(() => expect(screen.getByText("Question for Leo")).toBeTruthy());
        await swipeMessage("msg_d1");
        await fireEvent.changeText(screen.getByTestId("internal-composer-input"), "Draft for Leo");
        expect(screen.getByTestId("internal-composer-reply-banner")).toBeTruthy();

        await view.rerender(wrap("conv_g"));
        await waitFor(() => expect(screen.getByText("Hello group")).toBeTruthy());
        expect(screen.getByTestId("internal-composer-input").props.value).toBe("");
        expect(screen.queryByTestId("internal-composer-reply-banner")).toBeNull();
        await fireEvent.changeText(screen.getByTestId("internal-composer-input"), "Draft for group");
        await swipeMessage("msg_g1");
        expect(
            screen.getByTestId("internal-composer-reply-banner-quote").props.accessibilityLabel,
        ).toBe("In reply to Bia Costa: Hello group. Go to the original message");

        await view.rerender(wrap("conv_d"));
        await waitFor(() =>
            expect(screen.getByTestId("internal-message-msg_d1")).toBeTruthy(),
        );
        await waitFor(() =>
            expect(screen.getByTestId("internal-composer-input").props.value).toBe(
                "Draft for Leo",
            ),
        );
        expect(
            screen.getByTestId("internal-composer-reply-banner-quote").props.accessibilityLabel,
        ).toBe("In reply to Leo Mendes: Question for Leo. Go to the original message");
    });

    it("uploads internal files citing the original only on the first file", async () => {
        listMessagesMock.mockResolvedValue({
            items: [
                message({
                    id: "msg_orig",
                    text: "Original file request",
                    created_at: NOW + 1,
                    can_reply: true,
                }),
            ],
            next_cursor: null,
        });
        getDocumentAsync.mockResolvedValue({
            canceled: false,
            assets: [
                {
                    name: "one.pdf",
                    size: 1024,
                    mimeType: "application/pdf",
                    uri: "content://documents/one.pdf",
                    lastModified: 1,
                },
                {
                    name: "two.pdf",
                    size: 2048,
                    mimeType: "application/pdf",
                    uri: "content://documents/two.pdf",
                    lastModified: 2,
                },
            ],
        });
        mockUploadInternalAttachment
            .mockResolvedValueOnce(
                message({
                    id: "int_file_1",
                    author_id: "user:me",
                    author_name: "Marina Souza",
                    text: "Caption",
                    created_at: NOW + 10,
                }),
            )
            .mockResolvedValueOnce(
                message({
                    id: "int_file_2",
                    author_id: "user:me",
                    author_name: "Marina Souza",
                    text: "",
                    created_at: NOW + 11,
                }),
            );
        await build("conv_d");
        await waitFor(() =>
            expect(screen.getByText("Original file request")).toBeTruthy(),
        );
        await swipeMessage("msg_orig");
        await fireEvent.changeText(screen.getByTestId("internal-composer-input"), "Caption");
        await fireEvent.press(screen.getByTestId("internal-composer-attach"));
        await waitFor(() => expect(screen.getByText("one.pdf")).toBeTruthy());
        expect(screen.getByText("two.pdf")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("internal-send"));
        await waitFor(() => expect(mockUploadInternalAttachment).toHaveBeenCalledTimes(2));
        expect(mockUploadInternalAttachment.mock.calls[0]?.[0]).toMatchObject({
            file: expect.objectContaining({ name: "one.pdf" }),
            replyToMessageId: "msg_orig",
            caption: "Caption",
        });
        expect(mockUploadInternalAttachment.mock.calls[1]?.[0]).toMatchObject({
            file: expect.objectContaining({ name: "two.pdf" }),
            replyToMessageId: null,
            caption: "",
        });
        await waitFor(() =>
            expect(screen.getByTestId("internal-message-int_file_2")).toBeTruthy(),
        );
        expect(screen.queryByTestId("internal-composer-reply-banner")).toBeNull();
        expect(screen.getByTestId("internal-composer-input").props.value).toBe("");
    });

    it("offers copy text without reply when the server omits can_reply", async () => {
        listMessagesMock.mockResolvedValue({
            items: [message({ id: "msg_legacy", text: "Legacy internal text" })],
            next_cursor: null,
        });
        await build("conv_d");
        await waitFor(() => expect(screen.getByText("Legacy internal text")).toBeTruthy());
        const bubble = screen.getByTestId("internal-message-msg_legacy");
        expect(bubble.props.accessibilityActions).toBeUndefined();
        await longPressMessage("msg_legacy");
        expect(screen.getByTestId("message-sheet-copy")).toBeTruthy();
        expect(screen.queryByTestId("message-sheet-reply")).toBeNull();
        await pressSheetItem("message-sheet-copy");
        expect(mockClipboardSetString).toHaveBeenCalledWith("Legacy internal text");
        expect(screen.queryByTestId("internal-composer-reply-banner")).toBeNull();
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
    const swipe = screen.getByTestId(`internal-message-swipe-${messageId}`);
    await act(async () => {
        swipe.props.onStartShouldSetResponderCapture(replyTouchEvent(100, 300));
        await new Promise((resolve) => setTimeout(resolve, LONG_PRESS_MS + 40));
        swipe.props.onTouchEnd?.();
    });
}

async function swipeMessage(messageId: string) {
    const swipe = screen.getByTestId(`internal-message-swipe-${messageId}`);
    await act(async () => {
        swipe.props.onStartShouldSetResponderCapture(replyTouchEvent(100, 300));
        expect(swipe.props.onMoveShouldSetResponder(replyTouchEvent(113, 300))).toBe(true);
        swipe.props.onResponderGrant();
        swipe.props.onResponderMove(replyTouchEvent(168, 300));
        swipe.props.onResponderRelease();
    });
}

function allTestIds(): string[] {
    const ids: string[] = [];
    const walk = (node: unknown): void => {
        if (Array.isArray(node)) {
            node.forEach(walk);
            return;
        }
        if (node === null || typeof node !== "object") return;
        const record = node as { props?: { testID?: unknown }; children?: unknown };
        if (typeof record.props?.testID === "string") ids.push(record.props.testID);
        if (record.children !== undefined) walk(record.children);
    };
    walk(screen.toJSON());
    return ids;
}

function hasAncestor(node: { parent: unknown } | null, testID: string): boolean {
    let current = node as { parent: unknown; props?: { testID?: unknown } } | null;
    while (current !== null && current !== undefined) {
        if (current.props?.testID === testID) return true;
        current = current.parent as { parent: unknown; props?: { testID?: unknown } } | null;
    }
    return false;
}

function spyFlatListScroll() {
    const prototype = FlatList.prototype as unknown as {
        scrollToIndex: () => void;
        scrollToOffset: () => void;
    };
    const scrollToIndex = jest
        .spyOn(prototype, "scrollToIndex")
        .mockImplementation(() => undefined);
    const scrollToOffset = jest
        .spyOn(prototype, "scrollToOffset")
        .mockImplementation(() => undefined);
    return { scrollToIndex, scrollToOffset };
}
