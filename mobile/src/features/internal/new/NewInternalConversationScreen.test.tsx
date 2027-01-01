const mockSessionState = { canWrite: true, role: "operator" };
const mockPush = jest.fn();
const mockReplace = jest.fn();
const mockParams: { type?: string } = {};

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
    useLocalSearchParams: () => mockParams,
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
import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import {
    createInternalConversation,
    listInternalConversations,
    listInternalMessages,
    listOrganizationMembers,
} from "@console/api/internalChat";
import { listStructure } from "@console/api/structure";
import { I18nProvider, setLocale } from "../../../i18n";
import { darkTokens, ThemeProvider } from "../../../theme";
import { flattenedStyle, positiveBorderWidths } from "../../../ui/testStyles";
import { InternalInboxProvider } from "../InternalInboxProvider";
import { conversation, NOW } from "../list/testFixtures";
import { NewInternalConversationScreen } from "./NewInternalConversationScreen";

const listConversationsMock = listInternalConversations as jest.Mock;
const listMessagesMock = listInternalMessages as jest.Mock;
const membersMock = listOrganizationMembers as jest.Mock;
const createConversationMock = createInternalConversation as jest.Mock;
const structureMock = listStructure as jest.Mock;

const DIRECT = conversation({
    id: "conv_d",
    participants: [
        { actor_id: "user:me", role: "creator", added_at: NOW },
        { actor_id: "user:leo", role: "member", added_at: NOW + 1 },
    ],
});

const MEMBERS = [
    {
        department_id: "dep_1",
        actor_ids: ["user:me", "user:leo"],
        actors: [
            { actor_id: "user:me", display_name: "Marina Souza" },
            { actor_id: "user:leo", display_name: "Leo Mendes" },
        ],
    },
    {
        department_id: "dep_2",
        actor_ids: ["user:bia"],
        actors: [{ actor_id: "user:bia", display_name: "Bia Costa" }],
    },
];

async function build() {
    return render(
        <ThemeProvider>
            <I18nProvider>
                <InternalInboxProvider orgId="org_1">
                    <NewInternalConversationScreen />
                </InternalInboxProvider>
            </I18nProvider>
        </ThemeProvider>,
    );
}

beforeEach(() => {
    setLocale("en-US");
    mockSessionState.canWrite = true;
    mockPush.mockReset();
    mockReplace.mockReset();
    delete mockParams.type;
    listConversationsMock.mockReset();
    listConversationsMock.mockResolvedValue({ items: [], next_cursor: null });
    listMessagesMock.mockReset();
    listMessagesMock.mockResolvedValue({ items: [], next_cursor: null });
    membersMock.mockReset();
    membersMock.mockResolvedValue(MEMBERS);
    createConversationMock.mockReset();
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
        {
            id: "dep_2",
            org_id: "org_1",
            name: "Support",
            description: "",
            status: "active",
            created_at: 1,
            updated_at: 1,
            version: 1,
        },
    ]);
});

describe("NewInternalConversationScreen", () => {
    it("starts on the group flow when the route requests a new group", async () => {
        mockParams.type = "group";
        await build();
        expect(await screen.findByTestId("internal-new-group-name-input")).toBeTruthy();
        expect(screen.getByTestId("tab-group").props.accessibilityState).toMatchObject({
            selected: true,
        });
    });

    it("hides the search label while keeping the accessible name", async () => {
        await build();
        await screen.findByTestId("internal-new-member-user:leo");
        const input = screen.getByTestId("internal-new-search-input");
        expect(input.props.accessibilityLabel).toBe("Search internal conversations");
        expect(input.props.accessibilityLabelledBy).toBeUndefined();
        expect(screen.queryByText("Search internal conversations")).toBeNull();
    });

    it("lists members from the members API grouped by department and filters by search", async () => {
        await build();
        const leo = await screen.findByTestId("internal-new-member-user:leo");
        expect(screen.getByTestId("internal-new-member-user:bia")).toBeTruthy();
        expect(screen.queryByTestId("internal-new-member-user:me")).toBeNull();
        expect(screen.getByTestId("internal-new-department-name-dep_1").props.children).toBe(
            "Reception",
        );
        expect(screen.getByTestId("internal-new-department-name-dep_2").props.children).toBe(
            "Support",
        );
        expect(leo).toBeTruthy();

        await fireEvent.changeText(screen.getByTestId("internal-new-search-input"), "Bia");
        await waitFor(() =>
            expect(screen.queryByTestId("internal-new-member-user:leo")).toBeNull(),
        );
        expect(screen.getByTestId("internal-new-member-user:bia")).toBeTruthy();

        await fireEvent.changeText(screen.getByTestId("internal-new-search-input"), "Support");
        expect(screen.getByTestId("internal-new-member-user:bia")).toBeTruthy();
        expect(screen.queryByTestId("internal-new-member-user:leo")).toBeNull();

        await fireEvent.changeText(screen.getByTestId("internal-new-search-input"), "missing");
        expect(screen.getByTestId("internal-new-members-empty")).toBeTruthy();

        await fireEvent.changeText(screen.getByTestId("internal-new-search-input"), "");
        expect(screen.getByTestId("internal-new-member-user:leo")).toBeTruthy();
        expect(screen.getByTestId("internal-new-member-user:bia")).toBeTruthy();
    });

    it("validates and creates a group conversation with the selected members", async () => {
        const created = conversation({
            id: "conv_new",
            title: "Reception shift",
            type: "group",
            participants: [
                { actor_id: "user:me", role: "creator", added_at: NOW },
                { actor_id: "user:leo", role: "member", added_at: NOW + 1 },
                { actor_id: "user:bia", role: "member", added_at: NOW + 2 },
            ],
        });
        createConversationMock.mockResolvedValue(created);
        await build();
        await screen.findByTestId("internal-new-member-user:leo");

        await fireEvent.press(screen.getByTestId("tab-group"));
        const unchecked = screen.getByTestId("internal-new-member-check-user:leo");
        expect(positiveBorderWidths(unchecked.props.style)).toEqual([]);
        expect(flattenedStyle(unchecked.props.style).backgroundColor).toBe(
            darkTokens.pophLineReader,
        );
        expect(flattenedStyle(unchecked.props.style).borderRadius).toBe(4);
        await fireEvent.press(screen.getByTestId("internal-new-start"));
        expect(screen.getByTestId("internal-new-group-name-error").props.children).toBe(
            "Give the group a name.",
        );
        expect(screen.getByTestId("internal-new-members-error").props.children).toBe(
            "Select at least one colleague.",
        );
        expect(createConversationMock).not.toHaveBeenCalled();

        await fireEvent.press(screen.getByTestId("internal-new-member-user:leo"));
        await fireEvent.press(screen.getByTestId("internal-new-member-user:bia"));
        const checked = screen.getByTestId("internal-new-member-check-user:leo");
        expect(positiveBorderWidths(checked.props.style)).toEqual([]);
        expect(flattenedStyle(checked.props.style).backgroundColor).toBe(darkTokens.popAccent);
        expect(screen.getByText("2 selected")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("internal-new-member-user:leo"));
        expect(screen.getByText("1 selected")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("internal-new-member-user:leo"));
        await fireEvent.changeText(
            screen.getByTestId("internal-new-group-name-input"),
            "  Reception shift  ",
        );
        await fireEvent.press(screen.getByTestId("internal-new-start"));
        await waitFor(() =>
            expect(createConversationMock).toHaveBeenCalledWith("org_1", {
                title: "Reception shift",
                participant_ids: ["user:bia", "user:leo"],
            }),
        );
        await waitFor(() =>
            expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/internal/conv_new"),
        );
    });

    it("reuses an existing direct thread instead of creating another one", async () => {
        listConversationsMock.mockResolvedValue({ items: [DIRECT], next_cursor: null });
        await build();
        await screen.findByTestId("internal-new-member-user:leo");
        await waitFor(() =>
            expect(listConversationsMock).toHaveBeenCalledWith("org_1"),
        );
        await fireEvent.press(screen.getByTestId("internal-new-member-user:leo"));
        await fireEvent.press(screen.getByTestId("internal-new-start"));
        await waitFor(() =>
            expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/internal/conv_d"),
        );
        expect(createConversationMock).not.toHaveBeenCalled();
    });

    it("validates direct member selection and creates a direct conversation", async () => {
        const created = conversation({
            id: "conv_direct",
            type: "direct",
            participants: [
                { actor_id: "user:me", role: "creator", added_at: NOW },
                { actor_id: "user:bia", role: "member", added_at: NOW + 1 },
            ],
        });
        createConversationMock.mockResolvedValue(created);
        await build();
        await screen.findByTestId("internal-new-member-user:bia");
        await fireEvent.press(screen.getByTestId("internal-new-start"));
        expect(screen.getByTestId("internal-new-members-error").props.children).toBe(
            "Select the colleague of the conversation.",
        );
        expect(createConversationMock).not.toHaveBeenCalled();

        await fireEvent.press(screen.getByTestId("internal-new-member-user:bia"));
        await fireEvent.changeText(
            screen.getByTestId("internal-new-search-input"),
            "missing",
        );
        expect(screen.getByText("1 selected")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("internal-new-start"));
        await waitFor(() =>
            expect(createConversationMock).toHaveBeenCalledWith("org_1", {
                title: null,
                participant_ids: ["user:bia"],
            }),
        );
        await waitFor(() =>
            expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/internal/conv_direct"),
        );
    });

    it("shows the server error when creating the conversation fails", async () => {
        createConversationMock.mockRejectedValue(new Error("offline"));
        await build();
        await screen.findByTestId("internal-new-member-user:bia");
        await fireEvent.press(screen.getByTestId("internal-new-member-user:bia"));
        await fireEvent.press(screen.getByTestId("internal-new-start"));
        expect(await screen.findByTestId("internal-new-error")).toBeTruthy();
        expect(screen.getByTestId("internal-new-error").props.children).toBe(
            "Could not start the conversation.",
        );
        expect(mockPush).not.toHaveBeenCalled();
    });

    it("disables starting when the profile has no write access", async () => {
        mockSessionState.canWrite = false;
        await build();
        await screen.findByTestId("internal-new-member-user:bia");
        expect(screen.getByTestId("internal-new-read-only")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("internal-new-member-user:bia"));
        await fireEvent.press(screen.getByTestId("internal-new-start"));
        expect(createConversationMock).not.toHaveBeenCalled();
        expect(mockPush).not.toHaveBeenCalled();
    });
});
