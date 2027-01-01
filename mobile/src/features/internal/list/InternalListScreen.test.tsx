const mockSessionState = { canWrite: true, role: "operator" };
const mockPush = jest.fn();
const mockReplace = jest.fn();

jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("@console/hooks/useAvatarSource", () => ({
    useAvatarSource: jest.fn(() => null),
}));
jest.mock("@console/api/client", () => ({
    ...jest.requireActual("@console/api/client"),
    request: jest.fn(),
}));
jest.mock("@console/api/inbox", () => ({
    ...jest.requireActual("@console/api/inbox"),
    listConversations: jest.fn(),
}));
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
import type { ReactElement } from "react";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react-native";
import { ApiError } from "@console/api/client";
import { request } from "@console/api/client";
import { listConversations, type InboxConversation } from "@console/api/inbox";
import {
    createInternalConversation,
    listInternalConversations,
    listInternalMessages,
    listOrganizationMembers,
} from "@console/api/internalChat";
import { listStructure } from "@console/api/structure";
import { I18nProvider, setLocale } from "../../../i18n";
import { flatCatalogs } from "../../../i18n/catalog";
import { ThemeProvider } from "../../../theme";
import { resetContactsCapabilityCache } from "../../contacts/contactsCapability";
import { InternalInboxProvider } from "../InternalInboxProvider";
import { InternalListScreen } from "./InternalListScreen";
import { conversation, NOW, personalConversation } from "./testFixtures";

const listConversationsMock = listInternalConversations as jest.Mock;
const listMessagesMock = listInternalMessages as jest.Mock;
const membersMock = listOrganizationMembers as jest.Mock;
const structureMock = listStructure as jest.Mock;
const personalListMock = listConversations as jest.Mock;
const createConversationMock = createInternalConversation as jest.Mock;
const requestMock = request as jest.Mock;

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

function tree(orgId: string): ReactElement {
    return (
        <ThemeProvider>
            <I18nProvider>
                <InternalInboxProvider orgId={orgId}>
                    <InternalListScreen />
                </InternalInboxProvider>
            </I18nProvider>
        </ThemeProvider>
    );
}

async function build(orgId = "org_1") {
    return render(tree(orgId));
}

function personalPage(items: InboxConversation[]) {
    return { items, next_cursor: null };
}

beforeEach(() => {
    setLocale("en-US");
    mockSessionState.canWrite = true;
    mockPush.mockReset();
    mockReplace.mockReset();
    listConversationsMock.mockReset();
    listConversationsMock.mockResolvedValue({
        items: [DIRECT, GROUP],
        next_cursor: null,
    });
    personalListMock.mockReset();
    personalListMock.mockResolvedValue(personalPage([]));
    requestMock.mockReset();
    requestMock.mockImplementation(async (path: string) => {
        if (path.includes("/members")) return { items: [], next_cursor: null };
        if (path.includes("/integrations")) return { items: [], next_cursor: null };
        return {};
    });
    listMessagesMock.mockReset();
    listMessagesMock.mockResolvedValue({ items: [], next_cursor: null });
    createConversationMock.mockReset();
    resetContactsCapabilityCache();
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

type JsonNode = {
    type: string;
    props: Record<string, unknown>;
    children: Array<JsonNode | string> | null;
};

function testIdsInOrder(
    node: JsonNode | Array<JsonNode | string> | string | null,
): string[] {
    if (node === null || typeof node === "string") return [];
    if (Array.isArray(node)) return node.flatMap(testIdsInOrder);
    const ids: string[] = [];
    const testID = node.props["testID"];
    if (typeof testID === "string") ids.push(testID);
    if (node.children !== null) ids.push(...testIdsInOrder(node.children));
    return ids;
}

describe("InternalListScreen", () => {
    it("hides the search label while keeping the accessible name and order above the tabs", async () => {
        await build();
        await waitFor(() => expect(screen.getByTestId("internal-conversation-conv_d")).toBeTruthy());
        const input = screen.getByTestId("internal-search-input");
        expect(input.props.accessibilityLabel).toBe("Search internal conversations");
        expect(input.props.accessibilityLabelledBy).toBeUndefined();
        expect(screen.queryByText("Search internal conversations")).toBeNull();
        const ids = testIdsInOrder(
            screen.toJSON() as unknown as JsonNode | Array<JsonNode | string> | string | null,
        );
        expect(ids.indexOf("internal-list-title")).toBeLessThan(ids.indexOf("internal-search"));
        expect(ids.indexOf("internal-search")).toBeLessThan(ids.indexOf("internal-list-tabs"));
    });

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

    it.each(["pt-BR", "en-US"] as const)(
        "renders mixed team and personal rows with member labels (%s)",
        async (locale) => {
            setLocale(locale);
            const catalog = flatCatalogs[locale];
            const nullAgent = personalConversation({
                id: "p_null",
                agent_id: null,
                channel_owner_actor_id: "user:me",
                last_message: {
                    text: "Phone reply",
                    at: NOW + 20,
                    origin: "device",
                    author_name: null,
                },
            });
            const setAgent = personalConversation({
                id: "p_set",
                agent_id: "agent_7",
                channel_owner_actor_id: "user:leo",
                last_message_at: NOW + 10,
                last_message: {
                    text: "Customer message",
                    at: NOW + 10,
                    origin: "client",
                    author_name: null,
                },
            });
            personalListMock.mockResolvedValue(personalPage([nullAgent, setAgent]));
            await build();
            await waitFor(() =>
                expect(screen.getByTestId("conversation-row-p_null")).toBeTruthy(),
            );
            expect(screen.getByTestId("conversation-member-p_null").props.children).toBe(
                catalog["internal.personalLineMeta"].replace("{name}", "Marina Souza"),
            );
            expect(screen.getByTestId("conversation-member-p_set").props.children).toBe(
                catalog["internal.personalLineMeta"].replace("{name}", "Leo Mendes"),
            );
            expect(screen.getByTestId("conversation-preview-p_null").props.children).toBe(
                `${catalog["conversation.authorDevice"]}: Phone reply`,
            );
            expect(screen.getByTestId("conversation-preview-p_set").props.children).toBe(
                "Customer message",
            );
            expect(screen.getByTestId("internal-conversation-conv_d")).toBeTruthy();
            expect(
                within(screen.getByTestId("conversation-row-p_null")).getByText(
                    catalog["activeContact.personalTag"],
                ),
            ).toBeTruthy();
            expect(screen.getByTestId("conversation-personal-p_null")).toBeTruthy();
            expect(screen.getByTestId("conversation-personal-p_set")).toBeTruthy();
            expect(screen.queryByTestId("conversation-personal-conv_d")).toBeNull();
            await fireEvent.press(screen.getByTestId("conversation-row-p_null"));
            expect(mockPush).toHaveBeenCalledWith("/orgs/org_1/internal/line/p_null");
            expect(personalListMock).toHaveBeenCalledWith("org_1", {
                line: "personal",
                line_owner: "me",
                sort: "recent",
                limit: 200,
            });
        },
    );

    it("hides the new conversation action from readers", async () => {
        mockSessionState.canWrite = false;
        await build();
        await waitFor(() => expect(screen.getByTestId("internal-conversation-conv_d")).toBeTruthy());
        expect(screen.queryByTestId("internal-new-conversation")).toBeNull();
    });

    it("opens the new conversation sheet from the internal list and keeps group creation reachable", async () => {
        requestMock.mockImplementation(async (path: string) => {
            if (path.includes("/org_cap/capabilities")) {
                return {
                    contacts: { available: true },
                    active_contact: { available: true },
                };
            }
            if (path.includes("/org_cap/members")) {
                return {
                    items: [
                        {
                            department_id: "dep_1",
                            actor_ids: ["user:lia"],
                            actors: [{ actor_id: "user:lia", display_name: "Lia Prado" }],
                        },
                    ],
                    next_cursor: null,
                };
            }
            if (path.includes("/org_cap/active-contact/targets")) {
                return {
                    sections: [
                        {
                            source: "org",
                            label: "Company contacts",
                            items: [
                                {
                                    target: { kind: "contact", id: "ct_target" },
                                    name: "Target Person",
                                    phone: "5511900000099",
                                    avatar_url: null,
                                    origins: [{ kind: "whatsapp", label: "WhatsApp" }],
                                },
                            ],
                            next_cursor: null,
                        },
                    ],
                };
            }
            if (path.includes("/org_cap/departments")) return { items: [] };
            return { items: [], next_cursor: null };
        });
        await build("org_cap");
        await waitFor(() => expect(screen.getByTestId("internal-new-conversation")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("internal-new-conversation"));
        expect(await screen.findByTestId("active-contact-sheet")).toBeTruthy();
        expect(
            await screen.findByTestId("active-contact-picker-item-contact-ct_target"),
        ).toBeTruthy();
        expect(screen.getByTestId("active-contact-group")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("active-contact-group"));
        expect(mockPush).toHaveBeenCalledWith("/orgs/org_cap/internal/new?type=group");
    });

    it("shows only colleagues in the new conversation sheet when the server lacks the capability", async () => {
        requestMock.mockImplementation(async (path: string) => {
            if (path.includes("/org_leaf/capabilities")) {
                return {
                    contacts: { available: true },
                    active_contact: { available: false },
                };
            }
            if (path.includes("/org_leaf/members")) {
                return {
                    items: [
                        {
                            department_id: "dep_1",
                            actor_ids: ["user:lia"],
                            actors: [{ actor_id: "user:lia", display_name: "Lia Prado" }],
                        },
                    ],
                    next_cursor: null,
                };
            }
            if (path.includes("/org_leaf/departments")) return { items: [] };
            return { items: [], next_cursor: null };
        });
        createConversationMock.mockResolvedValue(
            conversation({
                id: "conv_internal",
                participants: [
                    { actor_id: "user:me", role: "creator", added_at: NOW },
                    { actor_id: "user:lia", role: "member", added_at: NOW },
                ],
            }),
        );
        await build("org_leaf");
        await fireEvent.press(await screen.findByTestId("internal-new-conversation"));
        await screen.findByTestId("active-contact-sheet");
        expect(
            await screen.findByTestId("active-contact-picker-person-user:lia"),
        ).toBeTruthy();
        expect(screen.queryByTestId("active-contact-picker-new-number")).toBeNull();
        expect(screen.queryByTestId("active-contact-picker-group-org")).toBeNull();
        await fireEvent.press(screen.getByTestId("active-contact-picker-person-user:lia"));
        await fireEvent.press(screen.getByTestId("active-contact-primary"));
        await waitFor(() =>
            expect(mockPush).toHaveBeenCalledWith("/orgs/org_leaf/internal/conv_internal"),
        );
        expect(createConversationMock).toHaveBeenCalledWith("org_leaf", {
            participant_ids: ["user:lia"],
        });
        expect(
            requestMock.mock.calls.some(([path]) =>
                String(path).includes("/active-contact/targets"),
            ),
        ).toBe(false);
    });

    it("resolves the owner from the people list when it is not in the session or team names", async () => {
        requestMock.mockImplementation(async (path: string) => {
            if (path.includes("/orgs/org_people/members")) {
                return {
                    items: [
                        {
                            department_id: "dep_1",
                            actor_ids: ["user:ana"],
                            actors: [{ actor_id: "user:ana", display_name: "Ana Owner" }],
                        },
                    ],
                    next_cursor: null,
                };
            }
            if (path.includes("/integrations")) return { items: [], next_cursor: null };
            return { items: [], next_cursor: null };
        });
        const personal = personalConversation({
            id: "p_ana",
            org_id: "org_people",
            agent_id: "agent_1",
            channel_owner_actor_id: "user:ana",
        });
        personalListMock.mockResolvedValue(personalPage([personal]));
        await build("org_people");
        await waitFor(() =>
            expect(screen.getByTestId("conversation-member-p_ana").props.children).toBe(
                "WhatsApp of Ana Owner",
            ),
        );
    });

    it("merges, orders and counts personal rows in tabs and searches personal fields", async () => {
        const catalog = flatCatalogs["en-US"];
        const recentPersonal = personalConversation({
            id: "p_new",
            client_name: "Alex Rivera",
            external_peer: "5511999990000",
            unread: 3,
            last_message: {
                text: "Newest",
                at: NOW + 10,
                origin: "client",
                author_name: null,
            },
        });
        const oldPersonal = personalConversation({
            id: "p_old",
            client_name: "Jordan Lee",
            unread: 0,
            last_message: {
                text: "Oldest",
                at: NOW + 1,
                origin: "client",
                author_name: null,
            },
        });
        personalListMock.mockResolvedValue(personalPage([oldPersonal, recentPersonal]));
        await build();
        await waitFor(() => expect(screen.getByTestId("conversation-row-p_new")).toBeTruthy());
        const list = screen.getByTestId("internal-list");
        expect(list.props.data.map((entry: { key: string }) => entry.key)).toEqual([
            "personal:p_new",
            "internal:conv_g",
            "internal:conv_d",
            "personal:p_old",
        ]);
        expect(screen.getByTestId("tab-all").props.accessibilityLabel).toBe(
            `${catalog["internal.tabAll"]} · 4`,
        );
        expect(screen.getByTestId("tab-unread").props.accessibilityLabel).toBe(
            `${catalog["internal.tabUnread"]} · 3`,
        );
        expect(screen.getByTestId("tab-direct").props.accessibilityLabel).toBe(
            `${catalog["internal.tabDirect"]} · 1`,
        );
        expect(screen.getByTestId("tab-group").props.accessibilityLabel).toBe(
            `${catalog["internal.tabGroups"]} · 1`,
        );
        await fireEvent.press(screen.getByTestId("tab-unread"));
        expect(
            screen
                .getByTestId("internal-list")
                .props.data.map((entry: { key: string }) => entry.key),
        ).toEqual(["personal:p_new", "internal:conv_g", "internal:conv_d"]);
        await fireEvent.press(screen.getByTestId("tab-direct"));
        expect(
            screen
                .getByTestId("internal-list")
                .props.data.map((entry: { key: string }) => entry.key),
        ).toEqual(["internal:conv_d"]);
        await fireEvent.press(screen.getByTestId("tab-group"));
        expect(
            screen
                .getByTestId("internal-list")
                .props.data.map((entry: { key: string }) => entry.key),
        ).toEqual(["internal:conv_g"]);
        await fireEvent.press(screen.getByTestId("tab-all"));

        await fireEvent.changeText(screen.getByTestId("internal-search-input"), "alex");
        expect(screen.getByTestId("conversation-row-p_new")).toBeTruthy();
        expect(screen.queryByTestId("conversation-row-p_old")).toBeNull();
        expect(screen.queryByTestId("internal-conversation-conv_d")).toBeNull();
        await fireEvent.changeText(screen.getByTestId("internal-search-input"), "(11) 99999");
        expect(screen.getByTestId("conversation-row-p_new")).toBeTruthy();
        await fireEvent.changeText(screen.getByTestId("internal-search-input"), "1199999");
        expect(screen.getByTestId("conversation-row-p_new")).toBeTruthy();
        await fireEvent.changeText(screen.getByTestId("internal-search-input"), "Bia Costa");
        expect(screen.getByTestId("internal-conversation-conv_g")).toBeTruthy();
        expect(screen.queryByTestId("conversation-row-p_new")).toBeNull();
        await fireEvent.changeText(screen.getByTestId("internal-search-input"), "nobody");
        expect(await screen.findByTestId("internal-filtered-empty")).toBeTruthy();
        expect(screen.queryByTestId("conversation-row-p_new")).toBeNull();
    });

    it("keeps team rows when only the personal query fails", async () => {
        personalListMock.mockRejectedValue(new Error("offline"));
        await build();
        await waitFor(() => expect(screen.getByTestId("internal-conversation-conv_d")).toBeTruthy());
        expect(screen.getByTestId("internal-conversation-conv_g")).toBeTruthy();
        expect(screen.queryByTestId("internal-list-error")).toBeNull();
        expect(screen.queryByTestId("conversation-row-p_null")).toBeNull();
    });

    it("shows the error state when the screen is empty and retries both queries", async () => {
        listConversationsMock.mockResolvedValue({ items: [], next_cursor: null });
        personalListMock.mockRejectedValueOnce(new Error("offline"));
        await build();
        expect(await screen.findByTestId("internal-list-error")).toBeTruthy();
        expect(listConversationsMock).toHaveBeenCalledTimes(1);
        expect(personalListMock).toHaveBeenCalledTimes(1);
        const recovered = personalConversation({ id: "p_recovered" });
        personalListMock.mockResolvedValueOnce(personalPage([recovered]));
        await fireEvent.press(screen.getByTestId("internal-list-retry"));
        await waitFor(() =>
            expect(screen.getByTestId("conversation-row-p_recovered")).toBeTruthy(),
        );
        expect(listConversationsMock).toHaveBeenCalledTimes(2);
        expect(personalListMock).toHaveBeenCalledTimes(2);
    });

    it("virtualizes a 200-item personal list instead of mounting every row", async () => {
        listConversationsMock.mockResolvedValue({ items: [], next_cursor: null });
        const items = Array.from({ length: 200 }, (_, index) =>
            personalConversation({
                id: `p_${String(index).padStart(3, "0")}`,
                client_name: `Contact ${index}`,
                last_message: {
                    text: `Message ${index}`,
                    at: NOW - index * 1000,
                    origin: "client",
                    author_name: null,
                },
                last_message_at: NOW - index * 1000,
            }),
        );
        personalListMock.mockResolvedValue(personalPage(items));
        await build();
        await waitFor(() => expect(screen.getByTestId("conversation-row-p_000")).toBeTruthy());
        expect(screen.getByTestId("internal-list").props.data).toHaveLength(200);
        const mountedPersonal = screen.queryAllByTestId(/^conversation-row-p_/);
        expect(mountedPersonal.length).toBeGreaterThan(0);
        expect(mountedPersonal.length).toBeLessThan(200);
    });
});
