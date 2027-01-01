jest.setTimeout(20_000);
jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("@console/hooks/useAvatarSource", () => ({
    useAvatarSource: jest.fn(() => null),
}));

const mockSetParams = jest.fn();
const mockPush = jest.fn();
let mockParams: Record<string, string | string[] | undefined> = {};
jest.mock("expo-router", () => ({
    useLocalSearchParams: () => mockParams,
    useRouter: () => ({ setParams: mockSetParams, push: mockPush }),
}));

const mockSessionValue = {
    canWrite: true,
    session: {
        token: "poph_test_token",
        scope: "org",
        orgs: [
            {
                id: "org_screen",
                name: "Alpha Clinic",
                slug: "alpha",
                status: "active",
                external_tenant_id: "tenant_alpha",
                config: {},
                created_at: 1,
                updated_at: 1,
                version: 1,
            },
        ],
        kind: "human",
        role: "operator",
        level: "write",
        user: {
            id: "actor_1",
            display_name: "Marina Souza",
            email: "marina@example.com",
            organizations: [],
        },
    },
};
jest.mock("../../session", () => ({
    useSession: () => mockSessionValue,
}));

const mockEventsValue = {
    orgId: "org_screen",
    events: [] as Array<{
        id: number;
        kind: string;
        conversationId: string | null;
        data: Record<string, unknown>;
    }>,
    status: "open" as "open" | "retrying" | "failed" | "idle" | "connecting",
    error: null as Error | null,
    lastEventId: null as number | null,
    openGeneration: 1,
    reconnect: jest.fn(),
};
jest.mock("../../shell/OrgEventsProvider", () => ({
    useOrgEventsContext: () => mockEventsValue,
}));

import "../../ui/testMocks";
import { useState } from "react";
import { act, fireEvent, screen, waitFor } from "@testing-library/react-native";
import type { InboxConversation } from "@console/api/inbox";
import { setToken } from "@console/api/client";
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

import { FakeServer } from "@console/testing/server";
import { setLocale } from "../../i18n";
import { resetContactsCapabilityCache } from "../contacts/contactsCapability";
import { controlBackground, darkTokens } from "../../theme";
import { flattenedStyle, positiveBorderWidths } from "../../ui/testStyles";
import { renderWithTheme } from "../../ui/testUtils";
import { InboxListScreen } from "./InboxListScreen";

const ORG = "org_screen";
const NOW = Date.now();

function conversation(
    overrides: Partial<InboxConversation> & { id: string },
): InboxConversation {
    return {
        org_id: ORG,
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        client_name: "Contact",
        agent_name: "Bia",
        agent: { id: "agent_1", name: "Bia" },
        summary: null,
        target_department_id: "dep_1",
        assignee_id: null,
        version: 1,
        created_at: NOW - 600_000,
        updated_at: NOW - 60_000,
        last_message_at: NOW - 60_000,
        last_message: {
            text: "preview",
            at: NOW - 60_000,
            origin: "client",
            author_name: null,
        },
        unread: 0,
        ...overrides,
    };
}

const FIXTURES: InboxConversation[] = [
    conversation({
        id: "conv_ai",
        client_name: "AI Contact",
        integration_id: "int_1",
        last_message: {
            text: "ai reply text",
            at: NOW - 60_000,
            origin: "agent",
            author_name: "Bia",
        },
    }),
    conversation({
        id: "conv_queue",
        client_name: "Queue Contact",
        status: "transferred",
        owner_type: "queue",
        integration_id: "int_2",
        transferred_at: NOW - 5 * 60_000,
        unread: 1,
        last_message: {
            text: "queue preview",
            at: NOW - 60_000,
            origin: "client",
            author_name: null,
        },
    }),
    conversation({
        id: "conv_mine",
        client_name: "Mine Contact",
        assignee_id: "user:actor_1",
        assignee: { id: "user:actor_1", name: "Marina Souza" },
        last_message: {
            text: "mine reply",
            at: NOW - 60_000,
            origin: "human",
            author_name: "Marina Souza",
        },
    }),
    conversation({
        id: "conv_closed",
        client_name: "Closed Contact",
        status: "closed",
        closed_by_name: "Marina Souza",
        last_message: {
            text: "closed preview",
            at: NOW - 60_000,
            origin: "client",
            author_name: null,
        },
    }),
];

const COUNTS = { all: 4, queue: 1, mine: 1, ai: 1, unread: 1, closed: 1 };

function filterFixtures(url: string): InboxConversation[] {
    const query = new URL(url, "http://localhost").searchParams;
    let items = [...FIXTURES];
    if (query.get("status") === "closed") {
        items = items.filter((item) => item.status === "closed");
    } else if (query.get("status") === "open") {
        items = items.filter((item) => item.status === "open");
    }
    if (query.get("queue") === "true") {
        items = items.filter((item) => item.owner_type === "queue");
    }
    if (query.get("assignee") === "me") {
        items = items.filter((item) => item.assignee_id === "user:actor_1");
    }
    if (query.get("unassigned") === "true") {
        items = items.filter(
            (item) => item.status === "open" && item.assignee_id === null,
        );
    }
    if (query.get("channel") !== null) {
        items = items.filter((item) => item.channel === query.get("channel"));
    }
    if (query.get("department") !== null) {
        items = items.filter(
            (item) => item.target_department_id === query.get("department"),
        );
    }
    if (query.get("unread") === "true") {
        items = items.filter((item) => (item.unread ?? 0) > 0);
    }
    const q = query.get("q");
    if (q !== null && q !== "") {
        const needle = q.toLowerCase();
        items = items.filter(
            (item) =>
                (item.client_name ?? "").toLowerCase().includes(needle) ||
                (item.last_message?.text ?? "").toLowerCase().includes(needle),
        );
    }
    return items;
}

const serverState = {
    activeContact: true,
    conversationPersonal: true,
};

const MEMBERS_PAGE = {
    items: [
        {
            department_id: "dep_1",
            actor_ids: ["user:lia"],
            actors: [{ actor_id: "user:lia", display_name: "Lia Prado" }],
        },
    ],
    next_cursor: null,
};

const TARGETS_PAGE = {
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

function checkPreview() {
    return {
        contact: { name: "Target Person", phone: "5511900000099", avatar_url: null },
        channels: [
            {
                integration_id: "int_personal",
                label: "My WhatsApp",
                personal_line: true,
                selected: true,
            },
        ],
        existing: null,
        assistant: null,
        suggested: "create",
    };
}

function installServer() {
    const server = new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations?`, (call) => ({
            status: 200,
            body: { items: filterFixtures(call.url), counts: COUNTS, next_cursor: null },
        }))
        .respond("GET", `/admin/v1/orgs/${ORG}/capabilities`, () => ({
            status: 200,
            body: {
                contacts: { available: true },
                active_contact: { available: serverState.activeContact },
            },
        }))
        .respond("GET", `/admin/v1/orgs/${ORG}/members`, () => ({
            status: 200,
            body: MEMBERS_PAGE,
        }))
        .respond("GET", `/admin/v1/orgs/${ORG}/active-contact/targets`, () => ({
            status: 200,
            body: TARGETS_PAGE,
        }))
        .respond("POST", `/admin/v1/orgs/${ORG}/active-contact/check`, () => ({
            status: 200,
            body: checkPreview(),
        }))
        .respond("POST", `/admin/v1/orgs/${ORG}/active-contact`, () => ({
            status: 201,
            body: {
                conversation_id: "cv_new",
                outcome: "created",
                personal: serverState.conversationPersonal,
            },
        }))
        .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
            status: 200,
            body: {
                items: [
                    { id: "dep_1", org_id: ORG, name: "Reception", status: "active" },
                    { id: "dep_2", org_id: ORG, name: "Sales", status: "active" },
                ],
                next_cursor: null,
            },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/integrations`, {
            status: 200,
            body: {
                items: [
                    {
                        id: "int_1",
                        kind: "whatsapp",
                        configuration: { phone: "5511999000001" },
                    },
                    {
                        id: "int_2",
                        kind: "whatsapp",
                        configuration: { phone: "5511999000002" },
                    },
                ],
                next_cursor: null,
            },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations/department-counts`, {
            status: 200,
            body: {
                departments: [
                    {
                        department_id: "dep_1",
                        open: 3,
                        unread: 1,
                        waiting: 1,
                        activity: true,
                    },
                ],
            },
        })
        .install();
    return server;
}

beforeEach(() => {
    setLocale("en-US");
    setToken("poph_test_token");
    mockParams = {};
    mockSetParams.mockReset();
    mockPush.mockReset();
    mockEventsValue.events = [];
    mockEventsValue.status = "open";
    mockEventsValue.openGeneration = 1;
    mockEventsValue.reconnect.mockReset();
    mockSessionValue.canWrite = true;
    serverState.activeContact = true;
    serverState.conversationPersonal = true;
    resetContactsCapabilityCache();
});

afterEach(() => {
    setToken(null);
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

describe("InboxListScreen", () => {
    it("renders search above department, filters and tabs with a hidden label", async () => {
        installServer();
        await renderWithTheme(<InboxListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("conversation-row-conv_ai")).toBeTruthy());
        const input = screen.getByTestId("inbox-search-input");
        expect(input.props.accessibilityLabel).toBe("Search conversations");
        expect(input.props.accessibilityLabelledBy).toBeUndefined();
        expect(screen.queryByText("Search conversations")).toBeNull();

        await fireEvent.press(screen.getByTestId("inbox-filter-button"));
        await fireEvent.press(screen.getByTestId("filter-channel-site"));
        await fireEvent.press(screen.getByTestId("inbox-filter-apply"));
        await waitFor(() => expect(screen.getByTestId("inbox-filter-chip-channel")).toBeTruthy());

        const ids = testIdsInOrder(
            screen.toJSON() as unknown as JsonNode | Array<JsonNode | string> | string | null,
        );
        const order = [
            "inbox-title",
            "inbox-search",
            "inbox-department-button",
            "inbox-filter-button",
            "inbox-filter-chip-channel",
            "inbox-scope-tabs",
        ].map((id) => ids.indexOf(id));
        expect(order.every((position) => position >= 0)).toBe(true);
        expect(order).toEqual([...order].sort((left, right) => left - right));
    });

    it("renders scopes, switches filters through URL params and shows department and filter sheets", async () => {
        const server = installServer();
        await renderWithTheme(<InboxListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("conversation-row-conv_ai")).toBeTruthy());
        expect(screen.getByTestId("inbox-title").props.children).toBe("Customer service");
        expect(screen.getByTestId("scope-tab-queue")).toBeTruthy();
        expect(screen.getByTestId("scope-tab-mine")).toBeTruthy();
        expect(screen.getByTestId("scope-tab-all")).toBeTruthy();
        expect(screen.getByTestId("scope-tab-ai")).toBeTruthy();
        expect(screen.getByTestId("scope-tab-closed")).toBeTruthy();
        expect(screen.getByTestId("scope-tab-queue-count").props.children).toBe(1);
        expect(screen.getByTestId("scope-tab-all-count").props.children).toBe(4);

        const departmentButton = screen.getByTestId("inbox-department-button");
        expect(positiveBorderWidths(departmentButton.props.style)).toEqual([]);
        expect(flattenedStyle(departmentButton.props.style).backgroundColor).toBe(
            darkTokens.popSurfaceCard,
        );

        await fireEvent.press(screen.getByTestId("scope-tab-mine"));
        expect(mockSetParams).toHaveBeenCalledWith({ scope: "mine", department: undefined });
        await waitFor(() =>
            expect(screen.getByTestId("conversation-row-conv_mine")).toBeTruthy(),
        );
        await waitFor(() =>
            expect(screen.queryByTestId("conversation-row-conv_ai")).toBeNull(),
        );
        expect(
            server
                .callsFor("GET", `/admin/v1/orgs/${ORG}/conversations`)
                .some((call) => call.url.includes("assignee=me")),
        ).toBe(true);

        const beforeRefresh = server.callsFor("GET", `/admin/v1/orgs/${ORG}/conversations?`).length;
        await fireEvent.press(screen.getByTestId("inbox-refresh"));
        await waitFor(() =>
            expect(
                server.callsFor("GET", `/admin/v1/orgs/${ORG}/conversations?`).length,
            ).toBeGreaterThan(beforeRefresh),
        );

        await fireEvent.press(screen.getByTestId("scope-tab-all"));
        await waitFor(() => expect(screen.getByTestId("inbox-group-queue")).toBeTruthy());
        expect(screen.getByTestId("inbox-group-mine")).toBeTruthy();
        expect(screen.getByTestId("inbox-group-active")).toBeTruthy();

        await fireEvent.changeText(screen.getByTestId("inbox-search-input"), "queue preview");
        await waitFor(() =>
            expect(screen.getByTestId("conversation-row-conv_queue")).toBeTruthy(),
        );
        await waitFor(() =>
            expect(screen.queryByTestId("conversation-row-conv_ai")).toBeNull(),
        );

        await fireEvent.changeText(screen.getByTestId("inbox-search-input"), "nothing found");
        await waitFor(() => expect(screen.getByTestId("inbox-no-results")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("inbox-no-results-action"));
        await waitFor(() =>
            expect(screen.getByTestId("conversation-row-conv_queue")).toBeTruthy(),
        );

        await fireEvent.press(screen.getByTestId("inbox-department-button"));
        expect(screen.getByTestId("inbox-department-sheet")).toBeTruthy();
        expect(screen.getByTestId("department-option-all")).toBeTruthy();
        expect(screen.getByTestId("department-option-dep_1")).toBeTruthy();
        expect(
            screen.getByTestId("department-seal-dep_1", { includeHiddenElements: true }),
        ).toBeTruthy();
        await waitFor(() =>
            expect(screen.getByTestId("department-count-dep_1").props.accessibilityLabel).toBe(
                "IN QUEUE · WAITING 1",
            ),
        );
        await fireEvent.press(screen.getByTestId("department-option-dep_1"));
        expect(mockSetParams).toHaveBeenLastCalledWith({
            scope: undefined,
            department: "dep_1",
        });
        await waitFor(() =>
            expect(screen.getByTestId("inbox-title").props.children).toBe("Reception"),
        );
        const activeDepartment = screen.getByTestId("inbox-department-button");
        expect(positiveBorderWidths(activeDepartment.props.style)).toEqual([]);
        expect(flattenedStyle(activeDepartment.props.style).backgroundColor).toBe(
            darkTokens.popAccentSoft,
        );
        expect(screen.getByTestId("inbox-back-all-departments")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("inbox-back-all-departments"));
        await waitFor(() =>
            expect(screen.getByTestId("inbox-title").props.children).toBe("Customer service"),
        );

        await fireEvent.press(screen.getByTestId("inbox-filter-button"));
        expect(screen.getByTestId("inbox-filter-sheet")).toBeTruthy();
        const selectedChoice = screen.getByTestId("filter-status-all");
        expect(positiveBorderWidths(selectedChoice.props.style)).toEqual([]);
        expect(flattenedStyle(selectedChoice.props.style).backgroundColor).toBe(
            darkTokens.popAccentSoft,
        );
        expect(screen.getByTestId("filter-status-all-check")).toBeTruthy();
        const unselectedChoice = screen.getByTestId("filter-status-closed");
        expect(positiveBorderWidths(unselectedChoice.props.style)).toEqual([]);
        expect(flattenedStyle(unselectedChoice.props.style).backgroundColor).toBe(
            controlBackground("card", "dark", "rest"),
        );
        expect(screen.queryByTestId("filter-status-closed-check")).toBeNull();
        await fireEvent.press(screen.getByTestId("filter-status-closed"));
        await fireEvent.press(screen.getByTestId("inbox-filter-apply"));
        await waitFor(() =>
            expect(screen.getByTestId("conversation-row-conv_closed")).toBeTruthy(),
        );
        await waitFor(() =>
            expect(screen.queryByTestId("conversation-row-conv_ai")).toBeNull(),
        );
        const chip = screen.getByTestId("inbox-filter-chip-status");
        expect(positiveBorderWidths(chip.props.style)).toEqual([]);
        expect(flattenedStyle(chip.props.style).backgroundColor).toBe(darkTokens.popAccentSoft);
        await fireEvent.press(screen.getByTestId("inbox-clear-filters"));
        await waitFor(() =>
            expect(screen.getByTestId("conversation-row-conv_ai")).toBeTruthy(),
        );

        await fireEvent.press(screen.getByTestId("inbox-filter-button"));
        await fireEvent.press(screen.getByTestId("filter-channel-site"));
        await fireEvent.press(screen.getByTestId("filter-unread-toggle"));
        await fireEvent.press(screen.getByTestId("inbox-filter-apply"));
        await waitFor(() => expect(screen.getByTestId("inbox-no-results")).toBeTruthy());
    });

    it("applies live org events without a connection notice on the screen", async () => {
        installServer();
        mockEventsValue.status = "retrying";
        let notify: () => void = () => undefined;
        function LiveScreen() {
            const [, setTick] = useState(0);
            notify = () => setTick((value) => value + 1);
            return <InboxListScreen orgId={ORG} />;
        }
        await renderWithTheme(<LiveScreen />);
        await waitFor(() => expect(screen.getByTestId("conversation-row-conv_ai")).toBeTruthy());
        expect(screen.queryByTestId("inbox-feed-banner")).toBeNull();
        expect(
            screen.queryByText(
                "Real-time connection interrupted. Reconnecting automatically…",
            ),
        ).toBeNull();
        expect(mockEventsValue.reconnect).not.toHaveBeenCalled();

        mockEventsValue.events = [
            {
                id: 1,
                kind: "message.created",
                conversationId: "conv_ai",
                data: { direction: "in" },
            },
        ];
        await act(async () => {
            notify();
        });
        await waitFor(() =>
            expect(screen.getByTestId("conversation-unread-conv_ai")).toBeTruthy(),
        );
    });

    it("shows the per-scope empty states", async () => {
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/conversations?`, {
                status: 200,
                body: {
                    items: [],
                    counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: 0, closed: 0 },
                    next_cursor: null,
                },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/integrations`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/conversations/department-counts`, {
                status: 200,
                body: { departments: [] },
            })
            .install();
        await renderWithTheme(<InboxListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("inbox-empty")).toBeTruthy());
        expect(screen.getByText("Customer conversations land here")).toBeTruthy();

        await fireEvent.press(screen.getByTestId("scope-tab-queue"));
        await waitFor(() =>
            expect(screen.getByText("No conversation in the queue")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("scope-tab-mine"));
        await waitFor(() =>
            expect(screen.getByText("No conversation assigned to you")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("scope-tab-ai"));
        await waitFor(() =>
            expect(screen.getByText("No conversation with the AI")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("scope-tab-closed"));
        await waitFor(() =>
            expect(screen.getByText("No closed conversation")).toBeTruthy(),
        );
    });

    it("shows the error state with retry and the denied state", async () => {
        let fail = true;
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/conversations?`, () =>
                fail
                    ? { status: 500, body: { code: "internal", message: "failed" } }
                    : {
                          status: 200,
                          body: {
                              items: [FIXTURES[0]],
                              counts: COUNTS,
                              next_cursor: null,
                          },
                      },
            )
            .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/integrations`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/conversations/department-counts`, {
                status: 200,
                body: { departments: [] },
            })
            .install();
        await renderWithTheme(<InboxListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("inbox-error")).toBeTruthy());
        expect(screen.getByText("Could not load the conversations")).toBeTruthy();
        fail = false;
        await fireEvent.press(screen.getByTestId("inbox-error-retry"));
        await waitFor(() =>
            expect(screen.getByTestId("conversation-row-conv_ai")).toBeTruthy(),
        );
    });

    it("shows the denied state on forbidden errors", async () => {
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/conversations?`, {
                status: 403,
                body: { code: "forbidden", message: "forbidden" },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/integrations`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/conversations/department-counts`, {
                status: 200,
                body: { departments: [] },
            })
            .install();
        await renderWithTheme(<InboxListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("inbox-denied")).toBeTruthy());
        expect(screen.getByText("You do not have access to this department")).toBeTruthy();
    });

    it("opens the new conversation sheet from the inbox and pushes the personal route", async () => {
        const server = installServer();
        await renderWithTheme(<InboxListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("conversation-row-conv_ai")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("inbox-new-conversation"));
        expect(await screen.findByTestId("active-contact-sheet")).toBeTruthy();
        const item = await screen.findByTestId("active-contact-picker-item-contact-ct_target");
        await fireEvent.press(item);
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-primary").props.accessibilityState).toMatchObject({
                disabled: false,
            }),
        );
        await fireEvent.press(screen.getByTestId("active-contact-primary"));
        await waitFor(() =>
            expect(mockPush).toHaveBeenCalledWith(`/orgs/${ORG}/internal/line/cv_new`),
        );
        expect(
            server.calls.filter(
                (call) =>
                    call.method === "POST" &&
                    call.url.endsWith(`/admin/v1/orgs/${ORG}/active-contact`),
            ),
        ).toHaveLength(1);
    });

    it("shows only colleagues in the new conversation sheet without the active contact capability", async () => {
        serverState.activeContact = false;
        installServer();
        await renderWithTheme(<InboxListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("conversation-row-conv_ai")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("inbox-new-conversation"));
        await screen.findByTestId("active-contact-sheet");
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-picker-person-user:lia")).toBeTruthy(),
        );
        expect(screen.queryByTestId("active-contact-picker-new-number")).toBeNull();
        expect(screen.queryByTestId("active-contact-picker-group-org")).toBeNull();
    });

    it("hides the new conversation action from readers", async () => {
        mockSessionValue.canWrite = false;
        installServer();
        await renderWithTheme(<InboxListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("conversation-row-conv_ai")).toBeTruthy());
        expect(screen.queryByTestId("inbox-new-conversation")).toBeNull();
    });
});
