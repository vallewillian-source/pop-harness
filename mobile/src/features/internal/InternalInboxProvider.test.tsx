const mockSessionState = { canWrite: true, role: "operator" };
const mockPush = jest.fn();
const mockReplace = jest.fn();
const mockResetInternalUnread = jest.fn();
const mockReconnect = jest.fn();
let mockEvents: import("@console/api/events").OrgEvent[] = [];
let mockFeedStatus: "idle" | "connecting" | "open" | "retrying" | "failed" = "open";
let mockOpenGeneration = 1;

jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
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
jest.mock("expo-router", () => ({
    useRouter: () => ({ push: mockPush, replace: mockReplace }),
}));
jest.mock("../../session", () => ({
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
jest.mock("../../shell", () => ({
    useOrgEventsContext: () => ({
        events: mockEvents,
        status: mockFeedStatus,
        reconnect: mockReconnect,
        openGeneration: mockOpenGeneration,
        resetInternalUnread: mockResetInternalUnread,
    }),
}));

import "../../ui/testMocks";
import type { ReactElement } from "react";
import { Text } from "react-native";
import { act, render, screen, waitFor } from "@testing-library/react-native";
import type { OrgEvent } from "@console/api/events";
import {
    addInternalParticipants,
    createInternalConversation,
    leaveInternalConversation,
    listInternalConversations,
    listInternalMessages,
    listOrganizationMembers,
    markInternalRead,
    removeInternalParticipant,
    sendInternalMessage,
} from "@console/api/internalChat";
import { listStructure } from "@console/api/structure";
import { I18nProvider, setLocale } from "../../i18n";
import { ThemeProvider } from "../../theme";
import {
    INTERNAL_MESSAGE_LIMIT,
    InternalInboxProvider,
    useInternalInbox,
    type InternalInboxContextValue,
} from "./InternalInboxProvider";
import type { ReplyTarget } from "@console/replies/types";
import { conversation, message, NOW } from "./list/testFixtures";

const listConversationsMock = listInternalConversations as jest.Mock;
const listMessagesMock = listInternalMessages as jest.Mock;
const markReadMock = markInternalRead as jest.Mock;
const sendMock = sendInternalMessage as jest.Mock;
const membersMock = listOrganizationMembers as jest.Mock;
const addParticipantsMock = addInternalParticipants as jest.Mock;
const removeParticipantMock = removeInternalParticipant as jest.Mock;
const leaveMock = leaveInternalConversation as jest.Mock;
const createConversationMock = createInternalConversation as jest.Mock;
const structureMock = listStructure as jest.Mock;

let current: InternalInboxContextValue | null = null;

function Capture() {
    current = useInternalInbox();
    return <Text testID="capture">{String(current.conversations.length)}</Text>;
}

function wrap(conversationId?: string): ReactElement {
    return (
        <ThemeProvider>
            <I18nProvider>
                <InternalInboxProvider orgId="org_1" conversationId={conversationId}>
                    <Capture />
                </InternalInboxProvider>
            </I18nProvider>
        </ThemeProvider>
    );
}

async function build(conversationId?: string) {
    return render(wrap(conversationId));
}

async function rerender(
    view: Awaited<ReturnType<typeof build>>,
    conversationId?: string,
) {
    await view.rerender(wrap(conversationId));
}

const DIRECT = conversation({
    id: "conv_d",
    unread: 2,
    event_seq: 100,
    last_message: {
        id: "msg_last",
        author_id: "user:leo",
        author_name: "Leo Mendes",
        text: "From the list",
        created_at: NOW + 2,
    },
});

const GROUP = conversation({
    id: "conv_g",
    title: "Reception shift",
    type: "group",
    unread: 0,
    event_seq: 100,
    participants: [
        { actor_id: "user:me", role: "creator", added_at: NOW },
        { actor_id: "user:leo", role: "member", added_at: NOW + 1 },
        { actor_id: "user:bia", role: "member", added_at: NOW + 2 },
    ],
    last_message_at: NOW + 5,
    updated_at: NOW + 5,
});

const MEMBERS = [
    {
        department_id: "dep_1",
        actor_ids: ["user:me", "user:leo", "user:bia"],
        actors: [
            { actor_id: "user:leo", display_name: "Leo From Members" },
            { actor_id: "user:bia", display_name: "Bia Costa" },
        ],
    },
];

const DEPARTMENTS = [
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
];

beforeEach(() => {
    setLocale("en-US");
    current = null;
    mockSessionState.canWrite = true;
    mockSessionState.role = "operator";
    mockPush.mockReset();
    mockReplace.mockReset();
    mockResetInternalUnread.mockReset();
    mockReconnect.mockReset();
    mockEvents = [];
    mockFeedStatus = "open";
    mockOpenGeneration = 1;
    listConversationsMock.mockReset();
    listConversationsMock.mockResolvedValue({
        items: [DIRECT, GROUP],
        next_cursor: null,
    });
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
    membersMock.mockReset();
    membersMock.mockResolvedValue(MEMBERS);
    structureMock.mockReset();
    structureMock.mockResolvedValue(DEPARTMENTS);
    addParticipantsMock.mockReset();
    removeParticipantMock.mockReset();
    leaveMock.mockReset();
    createConversationMock.mockReset();
});

afterEach(() => {
    setLocale("en-US");
});

describe("InternalInboxProvider", () => {
    it("loads conversations, names, previews and unread counts", async () => {
        await build();
        await waitFor(() => expect(current?.listLoading).toBe(false));
        expect(screen.getByTestId("capture").props.children).toBe("2");
        expect(current?.conversations.map((item) => item.id)).toEqual(["conv_g", "conv_d"]);
        expect(current?.conversationTitleOf(DIRECT)).toBe("Leo Mendes");
        expect(current?.conversationTitleOf(GROUP)).toBe("Reception shift");
        expect(current?.previews["conv_d"]?.text).toBe("From the list");
        expect(current?.unread).toEqual({ conv_d: 2 });
        expect(current?.pending).toEqual({});
        await waitFor(() =>
            expect(current?.departmentNames).toEqual({ dep_1: "Reception" }),
        );
        expect(current?.memberDepartments["user:leo"]).toBe("dep_1");
        expect(current?.names["user:leo"]).toBe("Leo Mendes");
        expect(current?.names["user:me"]).toBe("Marina Souza");
        expect(listConversationsMock).toHaveBeenCalledWith("org_1");
        expect(membersMock).toHaveBeenCalledWith("org_1");
        expect(structureMock).toHaveBeenCalledWith("department", "org_1");
    });

    it("captures the unread count on open and marks the conversation read automatically", async () => {
        const messages = [
            message({ id: "msg_1", text: "First", created_at: NOW + 1 }),
            message({ id: "msg_2", text: "Second", created_at: NOW + 2 }),
        ];
        listConversationsMock.mockResolvedValue({
            items: [{ ...DIRECT, unread: 3, event_seq: 5 }],
            next_cursor: null,
        });
        listMessagesMock.mockResolvedValue({ items: messages, next_cursor: null });
        await build("conv_d");
        await waitFor(() =>
            expect(markReadMock).toHaveBeenCalledWith("org_1", "conv_d", "msg_2"),
        );
        expect(current?.selected?.id).toBe("conv_d");
        expect(current?.messages.map((item) => item.text)).toEqual(["First", "Second"]);
        expect(current?.unreadOnOpen["conv_d"]).toBe(3);
        expect(current?.unread["conv_d"]).toBeUndefined();
        await waitFor(() =>
            expect(mockResetInternalUnread).toHaveBeenCalledWith("conv_d"),
        );
        expect(current?.names["user:leo"]).toBe("Leo Mendes");
    });

    it("sends with an optimistic bubble and retries after a failure", async () => {
        listConversationsMock.mockResolvedValue({
            items: [DIRECT],
            next_cursor: null,
        });
        await build("conv_d");
        await waitFor(() => expect(current?.listLoading).toBe(false));
        await waitFor(() => expect(current?.selected?.id).toBe("conv_d"));

        let rejectSend: (error: unknown) => void = () => undefined;
        sendMock.mockImplementationOnce(
            () =>
                new Promise((_, reject) => {
                    rejectSend = reject;
                }),
        );
        let pending: Promise<boolean> = Promise.resolve(false);
        await act(async () => {
            pending = current!.send("  Hello  ");
        });
        await waitFor(() => expect(current?.outgoing).toHaveLength(1));
        expect(current?.outgoing[0]).toMatchObject({
            text: "Hello",
            status: "sending",
            conversationId: "conv_d",
        });
        expect(current?.sending).toBe(true);
        expect(sendMock).toHaveBeenCalledWith("org_1", "conv_d", "Hello");

        await act(async () => {
            rejectSend(new Error("offline"));
            await pending;
        });
        expect(current?.outgoing[0]?.status).toBe("failed");
        expect(current?.sendError).toBe("Could not send the message.");
        expect(current?.sending).toBe(false);

        const key = current!.outgoing[0]!.key;
        const saved = message({ id: "msg_sent", author_id: "user:me", author_name: "Marina Souza", text: "Hello", created_at: NOW + 9 });
        sendMock.mockResolvedValueOnce(saved);
        await act(async () => {
            current!.retryOutgoing(key);
        });
        await waitFor(() => expect(current?.outgoing).toHaveLength(0));
        await waitFor(() =>
            expect(current?.messages.some((item) => item.id === "msg_sent")).toBe(true),
        );
        expect(current?.sendError).toBeNull();
        expect(sendMock).toHaveBeenCalledTimes(2);
    });

    it("loads every page up to 2000 messages", async () => {
        expect(INTERNAL_MESSAGE_LIMIT).toBe(2000);
        const all = Array.from({ length: 2100 }, (_, index) =>
            message({
                id: `msg_${String(index + 1).padStart(4, "0")}`,
                text: `Message ${index + 1}`,
                created_at: NOW + index + 1,
            }),
        );
        listMessagesMock.mockImplementation(
            async (
                _org: string,
                _id: string,
                cursor: string | null,
            ): Promise<{ items: typeof all; next_cursor: string | null }> => {
                if (cursor === null) {
                    return { items: all.slice(0, 200), next_cursor: all[199]!.id };
                }
                const start = all.findIndex((item) => item.id === cursor) + 1;
                if (start <= 0 || start >= all.length) {
                    return { items: [], next_cursor: null };
                }
                const items = all.slice(start, start + 200);
                const last = items[items.length - 1];
                return {
                    items,
                    next_cursor: start + 200 < all.length && last !== undefined ? last.id : null,
                };
            },
        );
        await build("conv_d");
        await waitFor(() => expect(current?.messages).toHaveLength(2000));
        expect(current?.messages[0]?.id).toBe("msg_0001");
        expect(current?.messages.some((item) => item.id === "msg_0201")).toBe(true);
        expect(current?.messages[1999]?.id).toBe("msg_2000");
        expect(listMessagesMock).toHaveBeenCalledTimes(10);
        expect(listMessagesMock).toHaveBeenLastCalledWith("org_1", "conv_d", "msg_1800");
    });

    it("keeps a message that arrives while the pages are still loading", async () => {
        listConversationsMock.mockResolvedValue({
            items: [{ ...DIRECT, unread: 0, event_seq: 5 }],
            next_cursor: null,
        });
        const firstPage = Array.from({ length: 200 }, (_, index) =>
            message({
                id: `msg_${String(index + 1).padStart(3, "0")}`,
                text: `Message ${index + 1}`,
                created_at: NOW + index + 1,
            }),
        );
        const secondPage = [
            message({ id: "msg_201", text: "Message 201", created_at: NOW + 201 }),
        ];
        const live = message({ id: "msg_202", text: "Arrived during load", created_at: NOW + 300 });
        let resolveFirstPage: (value: unknown) => void = () => undefined;
        const firstResponse = new Promise<unknown>((resolve) => {
            resolveFirstPage = resolve;
        });
        listMessagesMock.mockImplementation(
            async (
                _org: string,
                _id: string,
                cursor: string | null,
            ): Promise<{ items: typeof firstPage; next_cursor: string | null }> => {
                if (cursor === null) return (await firstResponse) as { items: typeof firstPage; next_cursor: string | null };
                if (cursor === "msg_200") return { items: secondPage, next_cursor: null };
                if (cursor === "msg_201") return { items: [live], next_cursor: null };
                return { items: [], next_cursor: null };
            },
        );
        const view = await build("conv_d");
        await waitFor(() => expect(listMessagesMock).toHaveBeenCalled());
        await waitFor(() => expect(current?.listLoading).toBe(false));
        await waitFor(() => expect(current?.selected?.id).toBe("conv_d"));
        mockEvents = [
            {
                id: 6,
                kind: "message.created",
                conversationId: "conv_d",
                data: { channel: "internal", author_id: "user:leo", author_name: "Leo Mendes" },
            },
        ];
        await rerender(view, "conv_d");
        await act(async () => {
            resolveFirstPage({ items: firstPage, next_cursor: "msg_200" });
        });
        await waitFor(() =>
            expect(current?.messages.map((item) => item.id)).toContain("msg_202"),
        );
        expect(current?.messages).toHaveLength(202);
        expect(current?.messages.map((item) => item.id)).toContain("msg_201");
        expect(listMessagesMock).toHaveBeenCalledWith("org_1", "conv_d", "msg_201");
        expect(markReadMock).toHaveBeenCalledWith("org_1", "conv_d", "msg_202");
    });

    it("sends text with the cited message and keeps the citation on retry", async () => {
        await build("conv_d");
        await waitFor(() => expect(current?.selected?.id).toBe("conv_d"));
        const replyTarget: ReplyTarget = {
            message_id: "msg_target",
            author: { kind: "member", id: "user:leo", name: "Leo Mendes", participant_number: null },
            kind: "text",
            text: "Question",
            duration_ms: null,
            file_name: null,
            protected: false,
            thumbnail: null,
        };
        let rejectSend: (error: unknown) => void = () => undefined;
        sendMock.mockImplementationOnce(
            () =>
                new Promise((_, reject) => {
                    rejectSend = reject;
                }),
        );
        let pending: Promise<boolean> = Promise.resolve(false);
        await act(async () => {
            pending = current!.send("Answer", replyTarget);
        });
        await waitFor(() => expect(current?.outgoing).toHaveLength(1));
        expect(current?.outgoing[0]?.reply).toEqual(replyTarget);
        expect(sendMock).toHaveBeenCalledWith("org_1", "conv_d", "Answer", "msg_target");
        await act(async () => {
            rejectSend(new Error("offline"));
            await pending;
        });
        expect(current?.outgoing[0]?.status).toBe("failed");
        expect(current?.outgoing[0]?.reply).toEqual(replyTarget);
        const key = current!.outgoing[0]!.key;
        sendMock.mockResolvedValueOnce(
            message({
                id: "msg_reply_sent",
                author_id: "user:me",
                author_name: "Marina Souza",
                text: "Answer",
                created_at: NOW + 9,
            }),
        );
        await act(async () => {
            current!.retryOutgoing(key);
        });
        await waitFor(() =>
            expect(current?.messages.some((item) => item.id === "msg_reply_sent")).toBe(true),
        );
        expect(sendMock).toHaveBeenLastCalledWith("org_1", "conv_d", "Answer", "msg_target");
    });

    it("ignores replayed events and applies live internal messages after the baseline", async () => {
        listConversationsMock
            .mockResolvedValueOnce({ items: [{ ...DIRECT, unread: 0 }], next_cursor: null })
            .mockResolvedValue({
                items: [
                    {
                        ...DIRECT,
                        last_message: {
                            id: "msg_live",
                            author_id: "user:live",
                            author_name: "Live Author",
                            text: "Live preview",
                            created_at: NOW + 10,
                        },
                        last_message_at: NOW + 10,
                    },
                ],
                next_cursor: null,
            });
        const view = await build();
        await waitFor(() => expect(current?.listLoading).toBe(false));

        const replay: OrgEvent = {
            id: 90,
            kind: "message.created",
            conversationId: "conv_d",
            data: {
                channel: "internal",
                author_id: "user:leo",
                author_name: "Leo Mendes",
            },
        };
        const live: OrgEvent = {
            id: 101,
            kind: "message.created",
            conversationId: "conv_d",
            data: {
                channel: "internal",
                author_id: "user:live",
                author_name: "Live Author",
            },
        };
        mockEvents = [replay, live];
        await rerender(view);
        await waitFor(() => expect(current?.unread["conv_d"]).toBe(1));
        expect(current?.pending["conv_d"]).toBe(true);
        await waitFor(() => expect(listConversationsMock).toHaveBeenCalledTimes(2), {
            timeout: 2000,
        });
        await waitFor(() => expect(current?.previews["conv_d"]?.text).toBe("Live preview"));
        expect(current?.unread["conv_d"]).toBe(1);

        mockEvents = [
            ...mockEvents,
            {
                id: 102,
                kind: "read.updated",
                conversationId: "conv_d",
                data: { channel: "internal", actor_id: "user:me" },
            },
        ];
        await rerender(view);
        await waitFor(() => expect(current?.unread["conv_d"]).toBeUndefined());
        expect(current?.pending["conv_d"]).toBeUndefined();
    });

    it("reloads the open conversation when a live message arrives", async () => {
        const first = message({ id: "msg_1", text: "First", created_at: NOW + 1 });
        const second = message({ id: "msg_2", text: "Live message", created_at: NOW + 3 });
        listConversationsMock.mockResolvedValue({
            items: [{ ...DIRECT, event_seq: 5 }],
            next_cursor: null,
        });
        listMessagesMock
            .mockResolvedValueOnce({ items: [first], next_cursor: null })
            .mockResolvedValue({ items: [first, second], next_cursor: null });
        const view = await build("conv_d");
        await waitFor(() =>
            expect(current?.messages.map((item) => item.id)).toEqual(["msg_1"]),
        );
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
        await rerender(view, "conv_d");
        await waitFor(() =>
            expect(current?.messages.map((item) => item.id)).toEqual(["msg_1", "msg_2"]),
        );
        expect(current?.unread["conv_d"]).toBeUndefined();
        await waitFor(() =>
            expect(markReadMock).toHaveBeenCalledWith("org_1", "conv_d", "msg_2"),
        );
    });

    it("reloads the open internal thread when message.updated arrives", async () => {
        const first = message({ id: "msg_1", text: "Original", created_at: NOW + 1 });
        const updated = message({
            id: "msg_1",
            text: "",
            created_at: NOW + 1,
            attachments: [
                {
                    id: "att_1",
                    name: "voice.ogg",
                    mime: "audio/ogg",
                    size_bytes: 100,
                    url: null,
                    kind: "audio",
                    media_state: "ready",
                    duration_ms: 42_000,
                    transcription_status: "ok",
                    transcription_text: "Transcribed",
                },
            ],
        });
        listConversationsMock.mockResolvedValue({
            items: [{ ...DIRECT, event_seq: 5 }],
            next_cursor: null,
        });
        listMessagesMock
            .mockResolvedValueOnce({ items: [first], next_cursor: null })
            .mockResolvedValue({ items: [updated], next_cursor: null });
        const view = await build("conv_d");
        await waitFor(() =>
            expect(current?.messages.map((item) => item.id)).toEqual(["msg_1"]),
        );
        expect(current?.messages[0]?.text).toBe("Original");

        mockEvents = [
            {
                id: 6,
                kind: "message.updated",
                conversationId: "conv_d",
                data: { message_id: "msg_1" },
            },
        ];
        await rerender(view, "conv_d");
        await waitFor(() => expect(listMessagesMock).toHaveBeenCalledTimes(2));
        await waitFor(() =>
            expect(current?.messages[0]?.attachments?.[0]?.transcription_text).toBe(
                "Transcribed",
            ),
        );
    });

    it("builds internal previews from media and refreshes them on message.updated", async () => {
        listConversationsMock.mockResolvedValueOnce({
            items: [
                {
                    ...DIRECT,
                    event_seq: 5,
                    last_message: {
                        id: "msg_a",
                        author_id: "user:leo",
                        author_name: "Leo Mendes",
                        text: "",
                        created_at: NOW,
                        media: {
                            kind: "audio",
                            duration_ms: 42_000,
                            transcription: "Spoken preview",
                        },
                    },
                },
            ],
            next_cursor: null,
        });
        const view = await build();
        await waitFor(() => expect(current?.listLoading).toBe(false));
        expect(current?.previews["conv_d"]?.text).toBe("Spoken preview");

        listConversationsMock.mockResolvedValue({
            items: [
                {
                    ...DIRECT,
                    event_seq: 6,
                    last_message: {
                        id: "msg_a",
                        author_id: "user:leo",
                        author_name: "Leo Mendes",
                        text: "",
                        created_at: NOW,
                        media: {
                            kind: "audio",
                            duration_ms: 42_000,
                            transcription: null,
                        },
                    },
                },
            ],
            next_cursor: null,
        });
        mockEvents = [
            {
                id: 6,
                kind: "message.updated",
                conversationId: "conv_d",
                data: { message_id: "msg_a" },
            },
        ];
        await rerender(view);
        await waitFor(
            () => expect(current?.previews["conv_d"]?.text).toBe("Audio 0:42"),
            { timeout: 2000 },
        );
    });

    it("reuses an existing direct conversation and leaves a group back to the list", async () => {
        await build();
        await waitFor(() => expect(current?.listLoading).toBe(false));
        await act(async () => {
            current!.startConversation({ type: "direct", participantIds: ["user:leo"] });
        });
        expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/internal/conv_d");
        expect(createConversationMock).not.toHaveBeenCalled();

        listConversationsMock.mockResolvedValue({
            items: [GROUP],
            next_cursor: null,
        });
        listMessagesMock.mockResolvedValue({ items: [], next_cursor: null });
        leaveMock.mockResolvedValue({ conversation_id: "conv_g", actor_id: "user:me", left: true });
        const view = await build("conv_g");
        await waitFor(() => expect(current?.selected?.id).toBe("conv_g"));
        await act(async () => {
            current!.leave();
        });
        expect(leaveMock).toHaveBeenCalledWith("org_1", "conv_g");
        await waitFor(() =>
            expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/internal"),
        );
        await rerender(view);
    });
});
