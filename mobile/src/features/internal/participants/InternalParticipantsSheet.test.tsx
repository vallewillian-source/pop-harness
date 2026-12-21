const mockSessionState = { canWrite: true, role: "operator" };
const mockPush = jest.fn();
const mockReplace = jest.fn();

jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("@console/api/internalChat", () => ({
    INTERNAL_ROLE_CREATOR: "creator",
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
import { Text } from "react-native";
import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import {
    addInternalParticipants,
    leaveInternalConversation,
    listInternalConversations,
    listInternalMessages,
    listOrganizationMembers,
    removeInternalParticipant,
} from "@console/api/internalChat";
import { listStructure } from "@console/api/structure";
import { I18nProvider, setLocale } from "../../../i18n";
import { ThemeProvider } from "../../../theme";
import { Button } from "../../../ui";
import { InternalInboxProvider, useInternalInbox } from "../InternalInboxProvider";
import { conversation, NOW } from "../list/testFixtures";
import { InternalParticipantsSheet } from "./InternalParticipantsSheet";

const listConversationsMock = listInternalConversations as jest.Mock;
const listMessagesMock = listInternalMessages as jest.Mock;
const membersMock = listOrganizationMembers as jest.Mock;
const addParticipantsMock = addInternalParticipants as jest.Mock;
const removeParticipantMock = removeInternalParticipant as jest.Mock;
const leaveMock = leaveInternalConversation as jest.Mock;
const structureMock = listStructure as jest.Mock;

const GROUP = conversation({
    id: "conv_g",
    title: "Reception shift",
    type: "group",
    created_by: "user:me",
    participants: [
        { actor_id: "user:me", role: "creator", added_at: NOW },
        {
            actor_id: "user:leo",
            role: "member",
            added_at: NOW + 1,
            display_name: "Leo Mendes",
        },
    ],
});

const DIRECT = conversation({
    id: "conv_d",
    type: "direct",
    created_by: "user:me",
    participants: [
        { actor_id: "user:me", role: "creator", added_at: NOW },
        { actor_id: "user:leo", role: "member", added_at: NOW + 1 },
    ],
});

const MEMBERS = [
    {
        department_id: "dep_1",
        actor_ids: ["user:me", "user:leo", "user:bia"],
        actors: [
            { actor_id: "user:me", display_name: "Marina Souza" },
            { actor_id: "user:leo", display_name: "Leo Mendes" },
            { actor_id: "user:bia", display_name: "Bia Costa" },
        ],
    },
];

function Harness() {
    const inbox = useInternalInbox();
    const events =
        inbox.selected === null ? [] : (inbox.systemEvents[inbox.selected.id] ?? []);
    return (
        <>
            <Button testID="open-participants" onPress={() => inbox.setDrawerOpen(true)}>
                Open
            </Button>
            <Text testID="selected-id">{inbox.selected?.id ?? ""}</Text>
            <Text testID="system-events">{JSON.stringify(events)}</Text>
            <InternalParticipantsSheet />
        </>
    );
}

async function build(conversationId = "conv_g") {
    return render(
        <ThemeProvider>
            <I18nProvider>
                <InternalInboxProvider orgId="org_1" conversationId={conversationId}>
                    <Harness />
                </InternalInboxProvider>
            </I18nProvider>
        </ThemeProvider>,
    );
}

async function openSheet() {
    await build();
    await waitFor(() => expect(screen.getByTestId("selected-id").props.children).toBe("conv_g"));
    await fireEvent.press(screen.getByTestId("open-participants"));
    expect(await screen.findByTestId("internal-participants-sheet")).toBeTruthy();
    await screen.findByTestId("internal-participant-candidate-user:bia");
}

beforeEach(() => {
    setLocale("en-US");
    mockSessionState.canWrite = true;
    mockSessionState.role = "operator";
    mockPush.mockReset();
    mockReplace.mockReset();
    listConversationsMock.mockReset();
    listConversationsMock.mockResolvedValue({ items: [GROUP], next_cursor: null });
    listMessagesMock.mockReset();
    listMessagesMock.mockResolvedValue({ items: [], next_cursor: null });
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
    addParticipantsMock.mockReset();
    removeParticipantMock.mockReset();
    leaveMock.mockReset();
});

describe("InternalParticipantsSheet", () => {
    it("lists participants and candidates and adds a member with a system event", async () => {
        const updated = {
            ...GROUP,
            participants: [
                ...GROUP.participants,
                {
                    actor_id: "user:bia",
                    role: "member",
                    added_at: NOW + 2,
                    display_name: "Bia Costa",
                },
            ],
        };
        addParticipantsMock.mockResolvedValue(updated);
        await openSheet();
        expect(screen.getByText("Participants")).toBeTruthy();
        expect(screen.getByText("Reception shift · 2 participants")).toBeTruthy();
        expect(screen.getByTestId("internal-participant-user:me")).toBeTruthy();
        expect(screen.getByTestId("internal-participant-user:leo")).toBeTruthy();
        expect(screen.getByTestId("internal-participant-you-user:me")).toBeTruthy();
        expect(await screen.findByText("CREATOR · Reception")).toBeTruthy();
        expect(await screen.findByTestId("internal-participant-candidate-user:bia")).toBeTruthy();
        expect(
            (await screen.findByTestId("internal-participants-department-name-dep_1")).props
                .children,
        ).toBe("Reception");

        await fireEvent.press(screen.getByTestId("internal-participant-add-user:bia"));
        await waitFor(() =>
            expect(addParticipantsMock).toHaveBeenCalledWith("org_1", "conv_g", ["user:bia"]),
        );
        await waitFor(() =>
            expect(screen.getByTestId("internal-participant-user:bia")).toBeTruthy(),
        );
        expect(screen.queryByTestId("internal-participant-candidate-user:bia")).toBeNull();
        await waitFor(() =>
            expect(screen.getByTestId("system-events").props.children).toContain(
                '"kind":"added"',
            ),
        );
        expect(screen.getByTestId("system-events").props.children).toContain('"user:bia"');
        expect(screen.getByText("Bia Costa")).toBeTruthy();
    });

    it("removes a participant only after confirming", async () => {
        const updated = {
            ...GROUP,
            participants: GROUP.participants.filter(
                (participant) => participant.actor_id !== "user:leo",
            ),
        };
        removeParticipantMock.mockResolvedValue(updated);
        await openSheet();
        expect(screen.queryByTestId("internal-participant-remove-user:me")).toBeNull();
        await fireEvent.press(screen.getByTestId("internal-participant-remove-user:leo"));
        expect(await screen.findByTestId("internal-remove-confirm")).toBeTruthy();
        expect(screen.getByText("Remove Leo Mendes from the group?")).toBeTruthy();
        expect(removeParticipantMock).not.toHaveBeenCalled();

        await fireEvent.press(screen.getByTestId("internal-remove-cancel"));
        expect(screen.queryByTestId("internal-remove-confirm")).toBeNull();
        expect(removeParticipantMock).not.toHaveBeenCalled();

        await fireEvent.press(screen.getByTestId("internal-participant-remove-user:leo"));
        await fireEvent.press(screen.getByTestId("internal-remove-confirm-button"));
        await waitFor(() =>
            expect(removeParticipantMock).toHaveBeenCalledWith("org_1", "conv_g", "user:leo"),
        );
        await waitFor(() =>
            expect(screen.queryByTestId("internal-participant-user:leo")).toBeNull(),
        );
        await waitFor(() =>
            expect(screen.getByTestId("system-events").props.children).toContain(
                '"kind":"removed"',
            ),
        );
        expect(screen.getByTestId("system-events").props.children).toContain('"user:leo"');
    });

    it("leaves the group only after confirming and returns to the list", async () => {
        leaveMock.mockResolvedValue({
            conversation_id: "conv_g",
            actor_id: "user:me",
            left: true,
        });
        await openSheet();
        await fireEvent.press(screen.getByTestId("internal-participants-leave"));
        expect(await screen.findByTestId("internal-leave-confirm")).toBeTruthy();
        expect(screen.getByText("Leave Reception shift?")).toBeTruthy();
        expect(screen.getByText("You stop receiving new messages from this group.")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("internal-leave-cancel"));
        expect(screen.queryByTestId("internal-leave-confirm")).toBeNull();
        expect(leaveMock).not.toHaveBeenCalled();

        await fireEvent.press(screen.getByTestId("internal-participants-leave"));
        await fireEvent.press(screen.getByTestId("internal-leave-confirm-button"));
        await waitFor(() =>
            expect(leaveMock).toHaveBeenCalledWith("org_1", "conv_g"),
        );
        await waitFor(() =>
            expect(mockReplace).toHaveBeenCalledWith("/orgs/org_1/internal"),
        );
        await waitFor(() => expect(screen.queryByTestId("internal-participants-sheet")).toBeNull());
    });

    it("shows no leave or remove controls on a direct conversation", async () => {
        listConversationsMock.mockResolvedValue({ items: [DIRECT], next_cursor: null });
        await build("conv_d");
        await waitFor(() => expect(screen.getByTestId("selected-id").props.children).toBe("conv_d"));
        await fireEvent.press(screen.getByTestId("open-participants"));
        expect(await screen.findByTestId("internal-participants-sheet")).toBeTruthy();
        expect(screen.queryByTestId("internal-participants-leave")).toBeNull();
        expect(screen.queryByTestId("internal-participant-remove-user:leo")).toBeNull();
        expect(
            await screen.findByTestId("internal-participant-candidate-user:bia"),
        ).toBeTruthy();
    });

    it("hides remove controls from a non-creator operator", async () => {
        listConversationsMock.mockResolvedValue({
            items: [{ ...GROUP, created_by: "user:leo" }],
            next_cursor: null,
        });
        await openSheet();
        expect(screen.queryByTestId("internal-participant-remove-user:leo")).toBeNull();
        expect(screen.getByTestId("internal-participants-leave")).toBeTruthy();
    });

    it("shows the error when updating participants fails", async () => {
        addParticipantsMock.mockRejectedValue(new Error("offline"));
        await openSheet();
        await fireEvent.press(screen.getByTestId("internal-participant-add-user:bia"));
        expect(await screen.findByTestId("internal-participants-error")).toBeTruthy();
        expect(screen.getByTestId("internal-participants-error").props.children).toBe(
            "Could not update the participants.",
        );
        expect(screen.getByTestId("internal-participant-candidate-user:bia")).toBeTruthy();
    });

    it("shows the leave error when leaving fails", async () => {
        leaveMock.mockRejectedValue(new Error("offline"));
        await openSheet();
        await fireEvent.press(screen.getByTestId("internal-participants-leave"));
        await fireEvent.press(screen.getByTestId("internal-leave-confirm-button"));
        expect(await screen.findByTestId("internal-participants-error")).toBeTruthy();
        expect(screen.getByTestId("internal-participants-error").props.children).toBe(
            "Could not leave the group.",
        );
        expect(mockReplace).not.toHaveBeenCalled();
        expect(screen.getByTestId("internal-participants-sheet")).toBeTruthy();
    });
});
