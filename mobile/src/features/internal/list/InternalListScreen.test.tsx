const mockSessionState = { canWrite: true, role: "operator" };
const mockPush = jest.fn();
const mockReplace = jest.fn();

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
        events: [],
        status: "open",
        reconnect: jest.fn(),
        openGeneration: 1,
        resetInternalUnread: jest.fn(),
    }),
}));

import "../../../ui/testMocks";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react-native";
import { ApiError } from "@console/api/client";
import {
    listInternalConversations,
    listInternalMessages,
    listOrganizationMembers,
} from "@console/api/internalChat";
import { listStructure } from "@console/api/structure";
import { I18nProvider, setLocale } from "../../../i18n";
import { ThemeProvider } from "../../../theme";
import { InternalInboxProvider } from "../InternalInboxProvider";
import { InternalListScreen } from "./InternalListScreen";
import { conversation, NOW } from "./testFixtures";

const listConversationsMock = listInternalConversations as jest.Mock;
const listMessagesMock = listInternalMessages as jest.Mock;
const membersMock = listOrganizationMembers as jest.Mock;
const structureMock = listStructure as jest.Mock;

const DIRECT = conversation({
    id: "conv_d",
    unread: 2,
    last_message: {
        id: "msg_d",
        author_id: "user:leo",
        author_name: "Leo Mendes",
        text: "Can you cover the 16h shift?",
        created_at: NOW + 2,
    },
});

const GROUP = conversation({
    id: "conv_g",
    title: "Reception shift",
    type: "group",
    unread: 1,
    participants: [
        { actor_id: "user:me", role: "creator", added_at: NOW },
        { actor_id: "user:leo", role: "member", added_at: NOW + 1 },
        { actor_id: "user:bia", role: "member", added_at: NOW + 2 },
    ],
    last_message_at: NOW + 5,
    updated_at: NOW + 5,
    last_message: {
        id: "msg_g",
        author_id: "user:bia",
        author_name: "Bia Costa",
        text: "Reception opens at eight",
        created_at: NOW + 5,
    },
});

async function build() {
    return render(
        <ThemeProvider>
            <I18nProvider>
                <InternalInboxProvider orgId="org_1">
                    <InternalListScreen />
                </InternalInboxProvider>
            </I18nProvider>
        </ThemeProvider>,
    );
}

beforeEach(() => {
    setLocale("en-US");
    mockPush.mockReset();
    mockReplace.mockReset();
    listConversationsMock.mockReset();
    listConversationsMock.mockResolvedValue({
        items: [DIRECT, GROUP],
        next_cursor: null,
    });
    listMessagesMock.mockReset();
    listMessagesMock.mockResolvedValue({ items: [], next_cursor: null });
    membersMock.mockReset();
    membersMock.mockResolvedValue([
        {
            department_id: "dep_1",
            actor_ids: ["user:me", "user:leo", "user:bia"],
            actors: [
                { actor_id: "user:leo", display_name: "Leo Mendes" },
                { actor_id: "user:bia", display_name: "Bia Costa" },
            ],
        },
    ]);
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

describe("InternalListScreen", () => {
    it("lists conversations with titles, previews and unread badges", async () => {
        await build();
        await waitFor(() => expect(screen.getByTestId("internal-conversation-conv_d")).toBeTruthy());
        expect(screen.getByTestId("internal-list-title").props.children).toBe("Internal chats");
        expect(screen.getByTestId("internal-conversation-conv_d")).toBeTruthy();
        expect(screen.getByTestId("internal-conversation-conv_g")).toBeTruthy();
        expect(screen.getByText("Leo Mendes")).toBeTruthy();
        expect(screen.getByText("Reception shift")).toBeTruthy();
        expect(screen.getByText("Can you cover the 16h shift?")).toBeTruthy();
        expect(screen.getByText("Bia Costa: Reception opens at eight")).toBeTruthy();
        expect(
            within(screen.getByTestId("internal-conversation-unread-conv_d")).getByText("2"),
        ).toBeTruthy();
        expect(
            within(screen.getByTestId("internal-conversation-unread-conv_g")).getByText("1"),
        ).toBeTruthy();

        await fireEvent.press(screen.getByTestId("internal-conversation-conv_d"));
        expect(mockPush).toHaveBeenCalledWith("/orgs/org_1/internal/conv_d");
    });

    it("searches by title and colleague name and clears the filters", async () => {
        await build();
        await waitFor(() => expect(screen.getByTestId("internal-conversation-conv_d")).toBeTruthy());
        await fireEvent.changeText(screen.getByTestId("internal-search-input"), "Bia");
        expect(screen.getByTestId("internal-conversation-conv_g")).toBeTruthy();
        expect(screen.queryByTestId("internal-conversation-conv_d")).toBeNull();

        await fireEvent.changeText(screen.getByTestId("internal-search-input"), "nobody");
        expect(await screen.findByText("No results")).toBeTruthy();
        expect(screen.getByText(/nobody/)).toBeTruthy();
        expect(screen.queryByTestId("internal-conversation-conv_g")).toBeNull();

        await fireEvent.press(screen.getByTestId("internal-clear-filters"));
        await waitFor(() =>
            expect(screen.getByTestId("internal-conversation-conv_d")).toBeTruthy(),
        );
        expect(screen.getByTestId("internal-search-input").props.value).toBe("");
    });

    it("splits direct conversations and groups in tabs", async () => {
        await build();
        await waitFor(() => expect(screen.getByTestId("internal-conversation-conv_d")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("tab-group"));
        expect(screen.getByTestId("internal-conversation-conv_g")).toBeTruthy();
        expect(screen.queryByTestId("internal-conversation-conv_d")).toBeNull();
        await fireEvent.press(screen.getByTestId("tab-direct"));
        expect(screen.getByTestId("internal-conversation-conv_d")).toBeTruthy();
        expect(screen.queryByTestId("internal-conversation-conv_g")).toBeNull();
        await fireEvent.press(screen.getByTestId("tab-unread"));
        expect(screen.getByTestId("internal-conversation-conv_d")).toBeTruthy();
        expect(screen.getByTestId("internal-conversation-conv_g")).toBeTruthy();
    });

    it("shows the empty state when there is no conversation", async () => {
        listConversationsMock.mockResolvedValue({ items: [], next_cursor: null });
        await build();
        expect(await screen.findByText("Talk with your team")).toBeTruthy();
        expect(screen.queryByTestId("internal-conversation-conv_d")).toBeNull();
    });

    it("shows the error state and retries the list", async () => {
        listConversationsMock.mockRejectedValueOnce(new Error("offline"));
        await build();
        expect(await screen.findByText("Could not load the internal chat")).toBeTruthy();
        listConversationsMock.mockResolvedValueOnce({
            items: [DIRECT],
            next_cursor: null,
        });
        await fireEvent.press(screen.getByTestId("internal-list-retry"));
        await waitFor(() =>
            expect(screen.getByTestId("internal-conversation-conv_d")).toBeTruthy(),
        );
    });

    it("shows the denied state for a forbidden list request", async () => {
        listConversationsMock.mockRejectedValue(
            new ApiError(403, "forbidden", "no access"),
        );
        await build();
        expect(
            await screen.findByText("You do not have access to this department"),
        ).toBeTruthy();
        await fireEvent.press(screen.getByTestId("internal-denied-action"));
        expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/inbox");
    });
});
