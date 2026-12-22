import "../../../markdown/testEsm";

const mockSessionState = { canWrite: true, role: "operator" };
const mockPush = jest.fn();
const mockReplace = jest.fn();
const mockResetInternalUnread = jest.fn();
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
jest.mock("expo-router", () => ({
    useRouter: () => ({ push: mockPush, replace: mockReplace }),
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
import type { OrgEvent } from "@console/api/events";
import {
    listInternalConversations,
    listInternalMessages,
    listOrganizationMembers,
    markInternalRead,
    sendInternalMessage,
} from "@console/api/internalChat";
import { listStructure } from "@console/api/structure";
import { I18nProvider, setLocale } from "../../../i18n";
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

function wrap(conversationId: string): ReactElement {
    return (
        <ThemeProvider>
            <I18nProvider>
                <InternalInboxProvider orgId="org_1" conversationId={conversationId}>
                    <InternalThreadScreen />
                </InternalInboxProvider>
            </I18nProvider>
        </ThemeProvider>
    );
}

async function build(conversationId: string) {
    return render(wrap(conversationId));
}

beforeEach(() => {
    setLocale("en-US");
    mockSessionState.canWrite = true;
    mockPush.mockReset();
    mockReplace.mockReset();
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
        expect(screen.getByText("INTERNAL · DIRECT")).toBeTruthy();
        expect(screen.getByText("YOU")).toBeTruthy();
        expect(screen.getByText("Marina Souza, Leo Mendes · 2 participants")).toBeTruthy();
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
        await fireEvent.press(screen.getByTestId("internal-thread-mark-read"));
        await waitFor(() => expect(markReadMock).toHaveBeenCalledTimes(2));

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
});
