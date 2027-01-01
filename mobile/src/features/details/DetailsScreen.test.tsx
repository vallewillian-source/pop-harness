jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);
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

import "../../ui/testMocks";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react-native";
import { SafeAreaInsetsContext } from "react-native-safe-area-context";
import type { ConversationAttachment, ConversationMessage } from "@console/api/conversation";
import type { InboxConversation } from "@console/api/inbox";
import { setRefreshHandler, setToken, whenExpired } from "@console/api/client";
import { configurePlatform } from "@console/platform";
import { FakeServer } from "@console/testing/server";
import { vi } from "vitest";
import { I18nProvider, setLocale, translate } from "../../i18n";
import { ThemeProvider } from "../../theme";
import { flattenedStyle, positiveBorderWidths } from "../../ui/testStyles";
import { DetailsScreen } from "./DetailsScreen";
import { formatStartedAt } from "./detailsData";

const mockClipboard = { setStringAsync: jest.fn(async (_text: string) => true) };
jest.mock("expo-clipboard", () => ({
    setStringAsync: (text: string) => mockClipboard.setStringAsync(text),
}));
const mockPush = jest.fn();
jest.mock("expo-router", () => ({
    useRouter: () => ({ push: mockPush }),
}));
const mockCreateThread = jest.fn();
jest.mock("@console/api/assistant", () => ({
    createThread: (...args: unknown[]) => mockCreateThread(...args),
}));

const mockSessionState = {
    canWrite: true,
    role: "operator" as string | null,
    actorId: "user:actor_1",
    actorName: "Marina Souza",
};
jest.mock("../../session", () => ({
    useSession: () => ({
        level: mockSessionState.canWrite ? "write" : "read",
        session: {
            token: "poph_test",
            scope: "org",
            orgs: [],
            kind: "human",
            role: mockSessionState.role,
            level: mockSessionState.canWrite ? "write" : "read",
            user: {
                id: mockSessionState.actorId,
                display_name: mockSessionState.actorName,
                email: "marina@example.com",
                organizations: [],
            },
        },
        canWrite: mockSessionState.canWrite,
    }),
}));

const mockEvents: {
    current: Array<{
        id: number;
        kind: string;
        conversationId: string | null;
        data: Record<string, unknown>;
    }>;
} = { current: [] };
const mockStream = {
    lastEventId: null as number | null,
    openGeneration: 1,
};
jest.mock("../../shell", () => ({
    useOrgEventsContext: () => ({
        orgId: "org_1",
        events: mockEvents.current,
        status: "open",
        error: null,
        lastEventId: mockStream.lastEventId,
        openGeneration: mockStream.openGeneration,
        reconnect: jest.fn(),
        inboxUnread: 0,
        inboxUnreadConversations: {},
        internalUnread: 0,
        internalUnreadConversations: {},
        refreshUnread: jest.fn(),
        resetInternalUnread: jest.fn(),
    }),
}));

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
    {
        id: "dep_2",
        org_id: "org_1",
        name: "Billing",
        description: "",
        status: "active",
        created_at: 1,
        updated_at: 1,
        version: 1,
    },
];

const INTEGRATIONS = [
    {
        id: "int_1",
        kind: "whatsapp",
        configuration: { phone: "5511999990000" },
    },
    {
        id: "int_2",
        kind: "whatsapp",
        configuration: { phone: "5521988880000" },
    },
];

const MEMBER_GROUPS = [
    {
        department_id: "dep_1",
        actor_ids: ["user:actor_1", "user:usr_2"],
        actors: [{ actor_id: "user:usr_2", display_name: "Second Agent" }],
    },
    {
        department_id: "dep_2",
        actor_ids: ["user:usr_3"],
        actors: [{ actor_id: "user:usr_3", display_name: "Third Agent" }],
    },
];

function conversation(
    overrides: Partial<InboxConversation> & { personal?: boolean } = {},
): InboxConversation & { personal?: boolean } {
    return {
        id: "conv_1",
        org_id: "org_1",
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        client_name: "Ana Paula",
        agent_name: "Bia",
        summary: null,
        target_department_id: "dep_1",
        assignee_id: null,
        version: 3,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        last_message_at: 1_700_000_000_000,
        integration_id: "int_1",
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
        text: "Hello",
        attachments: null,
        turn_id: null,
        created_at: 1_700_000_000_000,
        ...overrides,
    };
}

function attachment(overrides: Partial<ConversationAttachment> = {}): ConversationAttachment {
    return {
        id: "att_1",
        name: "exam.pdf",
        url: null,
        mime: "application/pdf",
        sizeBytes: 2048,
        ...overrides,
    };
}

let currentConversation: InboxConversation;
let currentMessages: ConversationMessage[];
let failClose = false;
let failTransfer = false;

function installServer(): FakeServer {
    return new FakeServer()
        .respond("GET", "/admin/v1/orgs/org_1/conversations/conv_1/messages", () => ({
            status: 200,
            body: { items: currentMessages, next_cursor: null },
        }))
        .respond("GET", "/admin/v1/orgs/org_1/departments", () => ({
            status: 200,
            body: { items: DEPARTMENTS },
        }))
        .respond("GET", "/admin/v1/orgs/org_1/integrations", () => ({
            status: 200,
            body: { items: INTEGRATIONS },
        }))
        .respond("GET", "/admin/v1/orgs/org_1/members", () => ({
            status: 200,
            body: { items: MEMBER_GROUPS, next_cursor: null },
        }))
        .respond("GET", "/admin/v1/orgs/org_1/conversations/conv_1", () => ({
            status: 200,
            body: currentConversation,
        }))
        .respond("POST", "/admin/v1/orgs/org_1/conversations/conv_1/transfer", (call) => {
            if (failTransfer) {
                return { status: 500, body: { code: "internal", message: "boom" } };
            }
            const body = call.body as { department_id?: string | null; reason?: string };
            currentConversation = {
                ...currentConversation,
                target_department_id: body.department_id ?? null,
                status: "transferred",
                owner_type: "queue",
                version: currentConversation.version + 1,
            };
            return { status: 200, body: currentConversation };
        })
        .respond("POST", "/admin/v1/orgs/org_1/conversations/conv_1/assign", (call) => {
            const body = call.body as { actor_id?: string | null };
            currentConversation = {
                ...currentConversation,
                assignee_id: body.actor_id ?? null,
                owner_type: "human",
                version: currentConversation.version + 1,
            };
            return { status: 200, body: currentConversation };
        })
        .respond("POST", "/admin/v1/orgs/org_1/conversations/conv_1/close", () => {
            if (failClose) {
                return {
                    status: 409,
                    body: { code: "conversation_without_assistant", message: "no assistant" },
                };
            }
            currentConversation = {
                ...currentConversation,
                status: "closed",
                owner_type: "closed",
                version: currentConversation.version + 1,
            };
            return { status: 200, body: currentConversation };
        })
        .respond("POST", "/admin/v1/orgs/org_1/conversations/conv_1/reopen", () => {
            currentConversation = {
                ...currentConversation,
                status: "open",
                owner_type: null,
                assignee_id: null,
                version: currentConversation.version + 1,
            };
            return { status: 200, body: currentConversation };
        })
        .install();
}

const mockDownload = jest.fn();
const mockBack = jest.fn();

function element() {
    return (
        <ThemeProvider>
            <I18nProvider>
                <DetailsScreen orgId="org_1" conversationId="conv_1" onBack={mockBack} />
            </I18nProvider>
        </ThemeProvider>
    );
}

beforeEach(() => {
    setLocale("en-US");
    setToken(null);
    setRefreshHandler(null);
    whenExpired(null);
    mockDownload.mockReset();
    mockBack.mockReset();
    mockPush.mockReset();
    mockCreateThread.mockReset();
    mockCreateThread.mockResolvedValue({ id: "thread_9" });
    mockClipboard.setStringAsync.mockReset();
    mockClipboard.setStringAsync.mockResolvedValue(true);
    configurePlatform({ download: mockDownload });
    mockSessionState.canWrite = true;
    mockSessionState.role = "operator";
    mockSessionState.actorId = "user:actor_1";
    mockSessionState.actorName = "Marina Souza";
    mockEvents.current = [];
    mockStream.lastEventId = null;
    mockStream.openGeneration = 1;
    failClose = false;
    failTransfer = false;
    currentConversation = conversation();
    currentMessages = [message()];
});

afterEach(() => {
    vi.unstubAllGlobals();
    configurePlatform({ download: () => undefined });
    setToken(null);
    setRefreshHandler(null);
    whenExpired(null);
});

describe("DetailsScreen", () => {
    it("shows the sections, owner card, contact, empty context and collapsed technical data", async () => {
        installServer();
        currentConversation = conversation({
            status: "transferred",
            agent_id: null,
            agent_name: null,
            owner_type: "queue",
            target_department_id: "dep_1",
        });
        mockStream.lastEventId = 42;
        const view = await render(element());

        await waitFor(() =>
            expect(screen.getByTestId("details-owner-title").props.children).toBe(
                "No assistant",
            ),
        );
        await waitFor(() =>
            expect(screen.getByTestId("details-owner-status").props.children).toBe(
                "Waiting for someone from Reception",
            ),
        );
        expect(
            screen.getByTestId("details-owner-tone", { includeHiddenElements: true }),
        ).toBeTruthy();
        expect(screen.queryByTestId("details-owner-avatar")).toBeNull();

        expect(screen.getByText("HANDLING")).toBeTruthy();
        expect(screen.getByText("CONTACT & CHANNEL")).toBeTruthy();
        expect(screen.getByText("CONTEXT & ATTACHMENTS")).toBeTruthy();
        expect(screen.getByText("TECHNICAL DATA & DELIVERY")).toBeTruthy();

        expect(screen.getByTestId("details-transfer-value").props.children).toBe("Reception");
        expect(screen.getByTestId("details-assign-value").props.children).toBe("No responsible");
        expect(screen.getByTestId("details-close-button")).toBeTruthy();

        expect(screen.getByTestId("details-contact-name").props.children).toBe("Ana Paula");
        for (const id of [
            "details-contact-name-row",
            "details-contact-peer-row",
            "details-contact-channel-row",
        ]) {
            expect(positiveBorderWidths(screen.getByTestId(id).props.style)).toEqual([]);
        }
        expect(screen.getByTestId("details-contact-peer").props.children).toBe(
            "+55 (11) 99999-0000",
        );
        expect(screen.getByTestId("details-contact-channel").props.children).toBe(
            "WhatsApp · via +55 (11) 99999-0000",
        );
        expect(screen.getByTestId("details-contact-started").props.children).toBe(
            formatStartedAt("en-US", currentConversation.created_at),
        );
        expect(screen.getByTestId("details-context-empty").props.children).toBe(
            "No summary or attachments in this conversation.",
        );

        expect(screen.queryByTestId("details-technical-content")).toBeNull();
        await fireEvent.press(screen.getByTestId("details-technical-toggle"));
        expect(screen.getByTestId("details-technical-content")).toBeTruthy();
        expect(screen.getByTestId("details-tech-conversation-id").props.children).toBe(
            "conv_1",
        );
        expect(screen.getByTestId("details-tech-adapter").props.children).toBe("whatsapp");
        expect(screen.getByTestId("details-tech-outbox").props.children).toBe("—");
        expect(screen.getByTestId("details-tech-outbox-note").props.children).toBe(
            "No per-conversation count in the API",
        );
        expect(screen.getByTestId("details-tech-last-event").props.children).toBe(42);

        expect(screen.getByTestId("details-tech-copy").props.accessibilityLabel).toBe("Copy");
        await fireEvent.press(screen.getByTestId("details-tech-copy"));
        await waitFor(() =>
            expect(mockClipboard.setStringAsync).toHaveBeenCalledWith("conv_1"),
        );
        expect(screen.getByTestId("details-tech-copy").props.accessibilityLabel).toBe("Copied");

        await fireEvent.press(screen.getByTestId("conversation-details-placeholder-back"));
        expect(mockBack).toHaveBeenCalledTimes(1);
        await view.unmount();
    });

    it("shows the AI owner card with the agent avatar", async () => {
        installServer();
        const view = await render(element());

        await waitFor(() => expect(screen.getByTestId("details-owner-title").props.children).toBe("Bia"));
        expect(screen.getByTestId("details-owner-status").props.children).toBe(
            "AI replying on its own",
        );
        expect(screen.getByTestId("details-owner-avatar")).toBeTruthy();
        await view.unmount();
    });

    it("keeps a non-phone peer as it is and omits the via number with one line", async () => {
        currentConversation = conversation({
            external_peer: "123@lid",
            integration_id: "int_2",
        });
        new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/conversations/conv_1/messages", {
                status: 200,
                body: { items: currentMessages, next_cursor: null },
            })
            .respond("GET", "/admin/v1/orgs/org_1/departments", {
                status: 200,
                body: { items: DEPARTMENTS },
            })
            .respond("GET", "/admin/v1/orgs/org_1/integrations", {
                status: 200,
                body: { items: [INTEGRATIONS[0]] },
            })
            .respond("GET", "/admin/v1/orgs/org_1/conversations/conv_1", {
                status: 200,
                body: currentConversation,
            })
            .install();
        const view = await render(element());

        await waitFor(() =>
            expect(screen.getByTestId("details-owner-title").props.children).toBe("Bia"),
        );
        expect(screen.getByTestId("details-contact-peer").props.children).toBe("123@lid");
        expect(screen.getByTestId("details-contact-channel").props.children).toBe("WhatsApp");
        await view.unmount();
    });

    it("shows the member line owner notice and hides transfer and assign on a personal line", async () => {
        installServer();
        currentConversation = conversation({
            agent_id: null,
            agent_name: null,
            channel_owner_actor_id: "user:usr_2",
            personal: true,
            status: "transferred",
            owner_type: "human",
            assignee_id: "user:usr_2",
            target_department_id: "dep_1",
        });
        const view = await render(element());

        await waitFor(() =>
            expect(screen.getByTestId("details-owner-title").props.children).toBe(
                "Second Agent",
            ),
        );
        expect(screen.getByTestId("details-owner-status").props.children).toBe(
            "Second Agent's WhatsApp",
        );
        expect(screen.getByTestId("details-owner-avatar")).toBeTruthy();
        expect(screen.queryByTestId("details-transfer-button")).toBeNull();
        expect(screen.queryByTestId("details-assign-button")).toBeNull();
        await view.unmount();
    });

    it("transfers the conversation to another department", async () => {
        const server = installServer();
        currentConversation = conversation({
            status: "transferred",
            agent_id: null,
            agent_name: null,
            owner_type: "queue",
            target_department_id: "dep_1",
        });
        const view = await render(element());

        await waitFor(() =>
            expect(screen.getByTestId("details-owner-status").props.children).toBe(
                "Waiting for someone from Reception",
            ),
        );
        await fireEvent.press(screen.getByTestId("details-transfer-button"));
        expect(await screen.findByTestId("details-transfer-sheet")).toBeTruthy();
        expect(screen.getByTestId("details-transfer-option-none")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("details-transfer-option-dep_2"));

        await waitFor(() =>
            expect(screen.getByTestId("details-transfer-value").props.children).toBe(
                "Billing",
            ),
        );
        const calls = server.callsFor("POST", "/conversations/conv_1/transfer");
        expect(calls).toHaveLength(1);
        expect(calls[0]?.body).toEqual({
            department_id: "dep_2",
            reason: "Department changed from the details panel",
        });
        expect(screen.getByTestId("details-owner-status").props.children).toBe(
            "Waiting for someone from Billing",
        );
        await view.unmount();
    });

    it("assigns a responsible from the department members", async () => {
        const server = installServer();
        mockSessionState.role = "manager";
        currentConversation = conversation({
            status: "transferred",
            agent_id: "agent_1",
            agent_name: "Bia",
            owner_type: "queue",
            assignee_id: null,
            target_department_id: "dep_1",
        });
        const view = await render(element());

        await waitFor(() => expect(screen.getByTestId("details-owner-title").props.children).toBe("In the queue"));
        await waitFor(() =>
            expect(server.callsFor("GET", "/admin/v1/orgs/org_1/members").length).toBeGreaterThan(0),
        );
        await fireEvent.press(screen.getByTestId("details-assign-button"));
        expect(await screen.findByTestId("details-assign-sheet")).toBeTruthy();
        expect(screen.getByTestId("details-assign-option-none")).toBeTruthy();
        expect(screen.getByTestId("details-assign-option-user:actor_1")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("details-assign-option-user:usr_2"));

        await waitFor(() =>
            expect(screen.getByTestId("details-owner-title").props.children).toBe("usr_2"),
        );
        const calls = server.callsFor("POST", "/conversations/conv_1/assign");
        expect(calls).toHaveLength(1);
        expect(calls[0]?.body).toEqual({ actor_id: "user:usr_2" });
        expect(screen.getByTestId("details-owner-status").props.children).toBe(
            "Handling now · AI paused",
        );
        expect(screen.getByTestId("details-assign-value").props.children).toBe("usr_2");
        await view.unmount();
    });

    it("closes with confirmation and reopens with confirmation", async () => {
        const server = installServer();
        const view = await render(element());

        await waitFor(() => expect(screen.getByTestId("details-owner-title").props.children).toBe("Bia"));
        await fireEvent.press(screen.getByTestId("details-close-button"));
        expect(await screen.findByTestId("details-close-sheet")).toBeTruthy();
        expect(screen.getByText("Close conversation")).toBeTruthy();
        expect(
            screen.getByText(
                "The conversation leaves the queue and the customer has no reply until someone reopens it.",
            ),
        ).toBeTruthy();
        await fireEvent.press(screen.getByTestId("details-close-confirm"));

        await waitFor(() =>
            expect(screen.getByTestId("details-owner-title").props.children).toBe("Closed"),
        );
        const closeCalls = server.callsFor("POST", "/conversations/conv_1/close");
        expect(closeCalls).toHaveLength(1);
        expect(closeCalls[0]?.headers["if-match"]).toBe("3");
        expect(screen.getByTestId("details-owner-status").props.children).toBe(
            "Reopen it to reply again",
        );
        expect(screen.queryByTestId("details-close-button")).toBeNull();
        expect(screen.queryByTestId("details-transfer-button")).toBeNull();
        expect(screen.queryByTestId("details-assign-button")).toBeNull();
        expect(screen.getByTestId("details-reopen-button")).toBeTruthy();

        await fireEvent.press(screen.getByTestId("details-reopen-button"));
        const reopenSheet = await screen.findByTestId("details-reopen-sheet");
        expect(reopenSheet).toBeTruthy();
        expect(within(reopenSheet).getByText("Reopen conversation")).toBeTruthy();
        expect(
            screen.getByText(
                "The conversation becomes active again and the assistant or an attendant can reply to the customer.",
            ),
        ).toBeTruthy();
        await fireEvent.press(screen.getByTestId("details-reopen-confirm"));

        await waitFor(() => expect(screen.getByTestId("details-owner-title").props.children).toBe("Bia"));
        const reopenCalls = server.callsFor("POST", "/conversations/conv_1/reopen");
        expect(reopenCalls).toHaveLength(1);
        expect(reopenCalls[0]?.headers["if-match"]).toBe("4");
        expect(screen.getByTestId("details-close-button")).toBeTruthy();
        expect(screen.getByTestId("details-transfer-button")).toBeTruthy();
        await view.unmount();
    });

    it("hides transfer and assign on a personal conversation and keeps close", async () => {
        installServer();
        currentConversation = conversation({
            personal: true,
            status: "open",
            assignee_id: "user:actor_1",
            assignee: { id: "user:actor_1", name: "Marina Souza" },
        });
        const view = await render(element());

        await waitFor(() =>
            expect(screen.getByTestId("details-owner-title").props.children).toBe("You"),
        );
        expect(screen.queryByTestId("details-transfer-button")).toBeNull();
        expect(screen.queryByTestId("details-assign-button")).toBeNull();
        expect(screen.getByTestId("details-close-button")).toBeTruthy();
        await view.unmount();
    });

    it("shows the action error inside the close confirmation and keeps it open", async () => {
        installServer();
        failClose = true;
        const view = await render(element());

        await waitFor(() => expect(screen.getByTestId("details-owner-title").props.children).toBe("Bia"));
        await fireEvent.press(screen.getByTestId("details-close-button"));
        await fireEvent.press(await screen.findByTestId("details-close-confirm"));

        const error = await screen.findByTestId("details-close-error");
        expect(error.props.children).toBe(
            "This conversation has no assistant to hand back to.",
        );
        expect(screen.getByTestId("details-close-sheet")).toBeTruthy();
        expect(screen.getByTestId("details-owner-title").props.children).toBe("Bia");
        await view.unmount();
    });

    it("shows a general action error outside the confirmation sheets", async () => {
        installServer();
        failTransfer = true;
        currentConversation = conversation({
            status: "transferred",
            agent_id: null,
            agent_name: null,
            owner_type: "queue",
            target_department_id: "dep_1",
        });
        const view = await render(element());

        await waitFor(() =>
            expect(screen.getByTestId("details-transfer-value").props.children).toBe("Reception"),
        );
        await fireEvent.press(screen.getByTestId("details-transfer-button"));
        await fireEvent.press(await screen.findByTestId("details-transfer-option-dep_2"));

        const error = await screen.findByTestId("details-action-error");
        expect(error.props.children).toBe("The action did not complete. Try again.");
        await view.unmount();
    });

    it("lists attachments, downloads them and marks an invalid id as unavailable", async () => {
        installServer();
        currentMessages = [
            message({
                attachments: [
                    {
                        id: "att_1",
                        name: "exam.pdf",
                        mime: "application/pdf",
                        size_bytes: 2048,
                        url: null,
                    },
                    {
                        id: "attachment-0",
                        name: "missing.pdf",
                        mime: "application/pdf",
                        size_bytes: 1024,
                        url: null,
                    },
                ],
            }),
        ];
        const view = await render(element());

        expect(await screen.findByTestId("details-attachment-att_1")).toBeTruthy();
        expect(screen.getByTestId("details-attachment-name-att_1").props.children).toBe(
            "exam.pdf",
        );
        expect(screen.getByText("2 KB")).toBeTruthy();
        expect(screen.getByTestId("details-attachment-error-attachment-0")).toBeTruthy();
        expect(screen.getByText("File unavailable")).toBeTruthy();

        await fireEvent.press(screen.getByTestId("details-attachment-download-att_1"));
        await waitFor(() =>
            expect(mockDownload).toHaveBeenCalledWith(
                "/admin/v1/orgs/org_1/conversations/conv_1/attachments/att_1",
                "exam.pdf",
            ),
        );
        await fireEvent.press(screen.getByTestId("details-attachment-retry-attachment-0"));
        expect(mockDownload).toHaveBeenCalledTimes(1);
        await view.unmount();
    });

    it("shows the summary and the empty attachments message", async () => {
        installServer();
        currentConversation = conversation({ summary: "Check-up values" });
        const view = await render(element());

        expect(await screen.findByTestId("details-context-summary")).toBeTruthy();
        expect(screen.getByTestId("details-context-summary").props.children).toBe(
            "Check-up values",
        );
        expect(screen.getByTestId("details-attachments-empty").props.children).toBe(
            "No attachments in this conversation.",
        );
        await view.unmount();
    });

    it("disables the controls for a read-only session", async () => {
        installServer();
        mockSessionState.canWrite = false;
        currentConversation = conversation({
            status: "transferred",
            agent_id: null,
            agent_name: null,
            owner_type: "queue",
            target_department_id: "dep_1",
        });
        const view = await render(element());

        await waitFor(() =>
            expect(screen.getByTestId("details-transfer-value").props.children).toBe("Reception"),
        );
        expect(
            screen.getByTestId("details-transfer-button").props.accessibilityState.disabled,
        ).toBe(true);
        expect(
            screen.getByTestId("details-assign-button").props.accessibilityState.disabled,
        ).toBe(true);
        expect(screen.queryByTestId("details-close-button")).toBeNull();
        await fireEvent.press(screen.getByTestId("details-transfer-button"));
        expect(screen.queryByTestId("details-transfer-sheet")).toBeNull();
        await view.unmount();
    });

    it("reloads the conversation when an update event arrives", async () => {
        const server = installServer();
        const view = await render(element());

        expect(await screen.findByTestId("details-contact-name")).toBeTruthy();
        expect(screen.getByTestId("details-contact-name").props.children).toBe("Ana Paula");
        currentConversation = conversation({ client_name: "Ana Paula Renamed" });
        mockEvents.current = [
            {
                id: 9,
                kind: "conversation.updated",
                conversationId: "conv_1",
                data: { conversation_id: "conv_1" },
            },
        ];
        await view.rerender(element());
        await waitFor(
            () =>
                expect(screen.getByTestId("details-contact-name").props.children).toBe(
                    "Ana Paula Renamed",
                ),
            { timeout: 2000 },
        );
        expect(server.callsFor("GET", "/conversations/conv_1").length).toBeGreaterThanOrEqual(2);
        await view.unmount();
    });

    it("shows the ask-bot row first and opens a bot thread with the conversation context", async () => {
        installServer();
        const view = await render(element());
        await waitFor(() => expect(screen.getByTestId("details-owner-title")).toBeTruthy());
        const tree = JSON.stringify(screen.toJSON());
        expect(tree.indexOf("details-ask-bot")).toBeGreaterThanOrEqual(0);
        expect(tree.indexOf("details-ask-bot")).toBeLessThan(
            tree.indexOf("details-section-control"),
        );
        const ask = screen.getByTestId("conversation-ask-bot");
        expect(ask.props.accessibilityLabel).toBe(
            translate("bot.askPopBot", { bot: translate("assistant.headerTitle") }),
        );
        expect(ask.props.accessibilityRole).toBe("button");
        expect(
            screen.getByText(
                translate("bot.askPopBot", { bot: translate("assistant.headerTitle") }),
            ),
        ).toBeTruthy();
        await fireEvent.press(ask);
        await waitFor(() => expect(mockCreateThread).toHaveBeenCalledWith("org_1"));
        await waitFor(() =>
            expect(mockPush).toHaveBeenCalledWith("/orgs/org_1/bot/thread_9"),
        );
        await view.unmount();
    });

    it("shows an error when the bot thread cannot be created", async () => {
        installServer();
        mockCreateThread.mockRejectedValueOnce(new Error("offline"));
        const view = await render(element());
        await waitFor(() =>
            expect(screen.getByTestId("conversation-ask-bot")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("conversation-ask-bot"));
        await waitFor(() =>
            expect(screen.getByTestId("conversation-ask-bot-error")).toBeTruthy(),
        );
        expect(screen.getByText(translate("assistant.error"))).toBeTruthy();
        expect(mockPush).not.toHaveBeenCalled();
        await view.unmount();
    });

    it("respects the bottom safe area inset from the route contract", async () => {
        installServer();
        const view = await render(
            <SafeAreaInsetsContext.Provider
                value={{ top: 0, left: 0, right: 0, bottom: 24 }}
            >
                {element()}
            </SafeAreaInsetsContext.Provider>,
        );
        await waitFor(() => expect(screen.getByTestId("details-owner-title")).toBeTruthy());
        expect(
            flattenedStyle(screen.getByTestId("conversation-details-placeholder").props.style)
                .paddingBottom,
        ).toBe(24);
        expect(
            flattenedStyle(screen.getByTestId("details-ask-bot").props.style).borderWidth,
        ).toBeUndefined();
        await view.unmount();
    });
});
