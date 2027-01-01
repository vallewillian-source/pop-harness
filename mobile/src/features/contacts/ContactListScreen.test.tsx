jest.setTimeout(20_000);
jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("@console/hooks/useAvatarSource", () => ({
    useAvatarSource: jest.fn(() => null),
}));

const mockPush = jest.fn();
jest.mock("expo-router", () => ({
    useRouter: () => ({ push: mockPush }),
}));

const mockSessionValue = {
    session: {
        token: "poph_test_token",
        scope: "org",
        orgs: [],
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
    canWrite: true,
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
import { act, fireEvent, screen, waitFor } from "@testing-library/react-native";
import { configurePlatform } from "@console/platform";
import type { ContactItem, ContactSource } from "@console/api/contacts";
import { setToken } from "@console/api/client";
import { setLocale } from "../../i18n";
import { ThemeProvider } from "../../theme";
import { flattenedStyle, positiveBorderWidths } from "../../ui/testStyles";
import { renderWithTheme } from "../../ui/testUtils";
import { ContactListScreen } from "./ContactListScreen";
import { readContactsListSnapshot, resetContactsListSnapshots } from "./contactListData";
import { resetContactsCapabilityCache } from "./contactsCapability";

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

const ORG = "org_screen";
const NOW = 1_700_000_000_000;
const SHOP = "int_shop";
const PERSONAL = "int_personal";
const EMPTY_CHANNEL = "int_empty";
const OFFLINE_CHANNEL = "int_offline";

const LETTER_ORDER = "ABCDEFGHIJKLMNOPQRSTUVWXYZ#".split("");

function item(
    id: string,
    name: string,
    origins: ContactItem["origins"],
    overrides: Partial<ContactItem> = {},
): ContactItem {
    return {
        id,
        name,
        letter: name.trim().charAt(0).toUpperCase(),
        phone: "5511900000000",
        avatar_version: null,
        origins,
        last_contact_at: NOW - 1_000,
        ...overrides,
    };
}

const SHOP_ORIGIN = { integration_id: SHOP, label: "Fictional Shop", kind: "whatsapp" };
const SECOND_ORIGIN = { integration_id: "int_second", label: "Second Shop", kind: "whatsapp" };
const PERSONAL_ORIGIN = { integration_id: PERSONAL, label: "Work phone", kind: "whatsapp" };

const ORG_CONTACTS: ContactItem[] = [
    item("ct_1", "Alice Novak", [SHOP_ORIGIN, SECOND_ORIGIN], { phone: "5511900000001" }),
    item("ct_2", "Bruno Meyer", [SHOP_ORIGIN]),
    item("ct_3", "Carla Ortiz", [SHOP_ORIGIN]),
    item("ct_4", "Daniel Kim", [SHOP_ORIGIN]),
    item("ct_5", "Eva Stone", [SHOP_ORIGIN]),
    item("ct_6", "Felix Park", [SHOP_ORIGIN]),
    item("ct_7", "Grace Lin", [SHOP_ORIGIN]),
    item("ct_8", "Hugo Moss", [SHOP_ORIGIN]),
];

const CHANNELS: Record<string, ContactItem[]> = {
    [SHOP]: [
        item("ct_shop_1", "Dora Park", [SHOP_ORIGIN]),
        item("ct_shop_2", "Dylan Reed", [SHOP_ORIGIN]),
    ],
    [PERSONAL]: [
        item("ct_personal_1", "Eva Stone", [PERSONAL_ORIGIN]),
        item("ct_personal_2", "Ezra Fox", [PERSONAL_ORIGIN]),
    ],
    [EMPTY_CHANNEL]: [],
    [OFFLINE_CHANNEL]: [item("ct_offline_1", "Olga Price", [{ integration_id: OFFLINE_CHANNEL, label: "Offline Shop", kind: "whatsapp" }])],
};

const SOURCES: ContactSource[] = [
    {
        integration_id: SHOP,
        label: "Fictional Shop",
        kind: "whatsapp",
        personal: false,
        status: "active",
        connection_state: "connected",
    },
    {
        integration_id: PERSONAL,
        label: "Work phone",
        kind: "whatsapp",
        personal: true,
        status: "active",
        connection_state: "connected",
    },
    {
        integration_id: EMPTY_CHANNEL,
        label: "Empty Shop",
        kind: "whatsapp",
        personal: false,
        status: "active",
        connection_state: "connected",
    },
    {
        integration_id: OFFLINE_CHANNEL,
        label: "Offline Shop",
        kind: "whatsapp",
        personal: false,
        status: "active",
        connection_state: "disconnected",
    },
];

function lettersFor(items: readonly ContactItem[]) {
    const counts = new Map<string, number>();
    for (const entry of items) counts.set(entry.letter, (counts.get(entry.letter) ?? 0) + 1);
    const letters: Array<{ letter: string; count: number; offset: number }> = [];
    let offset = 0;
    for (const letter of LETTER_ORDER) {
        const count = counts.get(letter) ?? 0;
        if (count <= 0) continue;
        letters.push({ letter, count, offset });
        offset += count;
    }
    return letters;
}

function buildBigContacts(): ContactItem[] {
    const total = 10_000;
    const base = Math.floor(total / LETTER_ORDER.length);
    let rest = total - base * LETTER_ORDER.length;
    const result: ContactItem[] = [];
    let index = 0;
    for (const letter of LETTER_ORDER) {
        let count = base;
        if (rest > 0) {
            count += 1;
            rest -= 1;
        }
        for (let position = 0; position < count; position += 1) {
            result.push(
                item(`ct_big_${index}`, `${letter} Contact ${index}`, [SHOP_ORIGIN], {
                    letter,
                    phone: `55119${String(index).padStart(8, "0")}`,
                }),
            );
            index += 1;
        }
    }
    return result;
}

const BIG_CONTACTS = buildBigContacts();
const BIG_LETTERS = lettersFor(BIG_CONTACTS);

const serverState = {
    big: false,
    listOffline: false,
    listError: false,
    shopSync: "ok" as "ok" | "syncing" | "error",
    emptySyncing: false,
    sourcesFail: false,
    activeContact: true,
    conversationPersonal: true,
    syncRequests: [] as Array<Record<string, unknown>>,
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

function syncFor(integrationId: string, total: number) {
    if (integrationId === EMPTY_CHANNEL) {
        return {
            state: serverState.emptySyncing ? "syncing" : "never",
            last_completed_at: null,
            total,
            hidden: 0,
            error_code: null,
        };
    }
    if (integrationId === SHOP && serverState.shopSync === "syncing") {
        return { state: "syncing", last_completed_at: null, total, hidden: 0, error_code: null };
    }
    if (integrationId === SHOP && serverState.shopSync === "error") {
        return { state: "error", last_completed_at: null, total, hidden: 0, error_code: "failed" };
    }
    return { state: "ok", last_completed_at: NOW, total, hidden: 0, error_code: null };
}

function installServer() {
    const server = new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/contacts/sources`, () => {
            if (serverState.sourcesFail) throw new Error("sources down");
            return { status: 200, body: { items: SOURCES } };
        })
        .respond("POST", `/admin/v1/orgs/${ORG}/contacts/sync`, (call) => {
            serverState.syncRequests.push((call.body ?? {}) as Record<string, unknown>);
            serverState.emptySyncing = true;
            return { status: 202, body: { requested: true } };
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/contacts?`, (call) => {
            if (serverState.listOffline) throw new Error("network down");
            if (serverState.listError) {
                return { status: 500, body: { code: "boom", message: "boom" } };
            }
            const url = new URL(call.url, "http://localhost");
            const integrationId = url.searchParams.get("integration_id");
            const q = (url.searchParams.get("q") ?? "").trim().toLowerCase();
            const offset = Number(url.searchParams.get("offset") ?? "0");
            const limit = Number(url.searchParams.get("limit") ?? "100");
            const source =
                serverState.big
                    ? BIG_CONTACTS
                    : integrationId === null
                      ? ORG_CONTACTS
                      : (CHANNELS[integrationId] ?? []);
            const mapped =
                integrationId === PERSONAL
                    ? source.map((entry) => ({ ...entry, origins: [PERSONAL_ORIGIN] }))
                    : source;
            const filtered =
                q === ""
                    ? mapped
                    : mapped.filter(
                          (entry) =>
                              entry.name.toLowerCase().includes(q) ||
                              (entry.phone ?? "").includes(q),
                      );
            return {
                status: 200,
                body: {
                    items: filtered.slice(offset, offset + limit),
                    total: filtered.length,
                    letters: serverState.big ? BIG_LETTERS : lettersFor(filtered),
                    sync: integrationId === null ? null : syncFor(integrationId, filtered.length),
                },
            };
        })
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
        .respond("GET", `/admin/v1/orgs/${ORG}/departments`, () => ({
            status: 200,
            body: { items: [] },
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
        .respond("POST", `/admin/v1/orgs/${ORG}/internal-conversations`, () => ({
            status: 200,
            body: {
                id: "cv_internal",
                org_id: ORG,
                channel: "internal",
                title: null,
                type: "direct",
                created_by: "user:actor_1",
                participants: [
                    { actor_id: "user:actor_1", role: "creator", added_at: NOW },
                    { actor_id: "user:lia", role: "member", added_at: NOW },
                ],
                created_at: NOW,
                updated_at: NOW,
                last_message_at: null,
            },
        }))
        .install();
    return server;
}

function defaultFetch(input: string | URL | Request, init?: RequestInit) {
    return globalThis.fetch(input, init);
}

beforeEach(() => {
    setLocale("en-US");
    setToken("poph_test_token");
    mockPush.mockReset();
    mockEventsValue.events = [];
    mockSessionValue.canWrite = true;
    serverState.big = false;
    serverState.listOffline = false;
    serverState.listError = false;
    serverState.shopSync = "ok";
    serverState.emptySyncing = false;
    serverState.sourcesFail = false;
    serverState.activeContact = true;
    serverState.conversationPersonal = true;
    serverState.syncRequests = [];
    resetContactsListSnapshots();
    resetContactsCapabilityCache();
    configurePlatform({ fetch: defaultFetch as never });
});

afterEach(() => {
    setToken(null);
    resetContactsListSnapshots();
});

describe("ContactListScreen", () => {
    it("retries a failed source request without losing the list", async () => {
        serverState.sourcesFail = true;
        installServer();
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await fireEvent.press(screen.getByTestId("contacts-source-button"));
        expect(await screen.findByText("Could not load contact sources.")).toBeTruthy();
        serverState.sourcesFail = false;
        await fireEvent.press(screen.getByText("Try again"));
        expect(await screen.findByTestId(`source-option-${SHOP}`)).toBeTruthy();
        expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy();
    });

    it("loads the organization contacts by default with origins on the second line", async () => {
        const server = installServer();
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());
        expect(screen.getByTestId("contacts-title").props.children).toBe("Contacts");
        expect(screen.getByTestId("contacts-source-label").props.children).toBe(
            "Organization contacts",
        );
        expect(screen.getByTestId("contact-name-ct_1").props.children).toBe("Alice Novak");
        expect(screen.getByTestId("contact-origin-ct_1").props.children).toBe(
            "WhatsApp · Fictional Shop",
        );
        expect(screen.getByTestId("contact-origin-ct_2").props.children).toBe(
            "WhatsApp · Fictional Shop",
        );
        expect(screen.getByText("+1")).toBeTruthy();
        expect(screen.getByTestId("contact-row-ct_1").props.accessibilityLabel).toContain("WhatsApp · Second Shop");
        expect(screen.getByTestId("contacts-total").props.children).toBe("8 contacts");
        const listCalls = server.callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`);
        expect(listCalls).toHaveLength(1);
        expect(listCalls[0]?.url).not.toContain("integration_id=");
        expect(listCalls[0]?.url).toContain("limit=100");
        expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/contacts/sources`)).toHaveLength(1);
        const sourceButton = screen.getByTestId("contacts-source-button");
        expect(flattenedStyle(sourceButton.props.style).minHeight).toBe(44);
        expect(positiveBorderWidths(sourceButton.props.style)).toEqual([]);
        expect(positiveBorderWidths(screen.getByTestId("contact-row-ct_1").props.style)).toEqual(
            [],
        );
        expect(positiveBorderWidths(screen.getByTestId("contacts-screen").props.style)).toEqual(
            [],
        );
    });

    it("switches between the organization, a channel and a personal line through the source sheet", async () => {
        const server = installServer();
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());

        await fireEvent.press(screen.getByTestId("contacts-source-button"));
        expect(screen.getByTestId("contacts-source-sheet")).toBeTruthy();
        expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`)).toHaveLength(1);
        expect(screen.getByTestId("source-option-org")).toBeTruthy();
        expect(screen.getByTestId(`source-option-${SHOP}`)).toBeTruthy();
        expect(screen.getByTestId(`source-option-${PERSONAL}`).props.accessibilityLabel).toContain(
            "My WhatsApp",
        );

        await fireEvent.press(screen.getByTestId(`source-option-${SHOP}`));
        await waitFor(() =>
            expect(screen.getByTestId("contact-row-ct_shop_1")).toBeTruthy(),
        );
        expect(screen.getByTestId("contacts-source-label").props.children).toBe(
            "Fictional Shop",
        );
        expect(
            server
                .callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`)
                .some((call) => call.url.includes(`integration_id=${SHOP}`)),
        ).toBe(true);
        expect(screen.queryByTestId("contact-row-ct_1")).toBeNull();

        await fireEvent.press(screen.getByTestId("contacts-source-button"));
        await fireEvent.press(screen.getByTestId(`source-option-${PERSONAL}`));
        await waitFor(() =>
            expect(screen.getByTestId("contact-row-ct_personal_1")).toBeTruthy(),
        );
        expect(screen.getByTestId("contacts-source-label").props.children).toBe(
            "My WhatsApp",
        );
        expect(screen.getByTestId("contact-origin-ct_personal_1").props.children).toBe(
            "WhatsApp · My WhatsApp",
        );
        expect(
            server
                .callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`)
                .some((call) => call.url.includes(`integration_id=${PERSONAL}`)),
        ).toBe(true);

        await fireEvent.press(screen.getByTestId("contacts-source-button"));
        await fireEvent.press(screen.getByTestId("source-option-org"));
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());
        expect(screen.getByTestId("contacts-source-label").props.children).toBe(
            "Organization contacts",
        );
    });

    it("debounces the search by 250 ms and clears an empty result", async () => {
        const server = installServer();
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());
        const before = server.callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`).length;
        await fireEvent.changeText(screen.getByTestId("contacts-search-input"), "ali");
        expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`)).toHaveLength(before);
        await waitFor(
            () =>
                expect(
                    server
                        .callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`)
                        .some((call) => call.url.includes("q=ali")),
                ).toBe(true),
            { timeout: 2_000 },
        );
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());
        expect(screen.queryByTestId("contact-row-ct_2")).toBeNull();

        await fireEvent.changeText(screen.getByTestId("contacts-search-input"), "zzz");
        await waitFor(() => expect(screen.getByTestId("contacts-no-results")).toBeTruthy(), {
            timeout: 2_000,
        });
        expect(screen.getByText("No matching contacts")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("contacts-clear-search"));
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_2")).toBeTruthy(), {
            timeout: 2_000,
        });
        expect(screen.getByTestId("contacts-search-input").props.value).toBe("");
    });

    it("matches a partial phone number in the search", async () => {
        installServer();
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());
        await fireEvent.changeText(screen.getByTestId("contacts-search-input"), "5511900000001");
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy(), {
            timeout: 2_000,
        });
        await waitFor(() => expect(screen.queryByTestId("contact-row-ct_2")).toBeNull(), {
            timeout: 2_000,
        });
    });

    it("disables empty index letters and jumps to a letter page", async () => {
        const server = installServer();
        serverState.big = true;
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_big_0")).toBeTruthy());
        const list = screen.getByTestId("contacts-list");
        expect(list.props.data).toHaveLength(10_000 + 27);
        expect(list.props.getItemLayout(list.props.data, 0)).toEqual({
            length: 28,
            offset: 0,
            index: 0,
        });
        expect(list.props.getItemLayout(list.props.data, 1)).toEqual({
            length: 64,
            offset: 28,
            index: 1,
        });
        const renderedRows = screen.queryAllByTestId(/^contact-row-/);
        expect(renderedRows.length).toBeGreaterThan(0);
        expect(renderedRows.length).toBeLessThan(100);
        expect(screen.getByTestId("contacts-total").props.children).toBe("10,000 contacts");
        expect(
            screen.getByTestId("letter-index-Q").props.accessibilityState.disabled,
        ).toBe(false);
        await fireEvent.press(screen.getByTestId("letter-index-M"));
        await waitFor(() =>
            expect(
                server
                    .callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`)
                    .some((call) => call.url.includes("offset=4400")),
            ).toBe(true),
        );
    });

    it("disables letters without contacts in a smaller list", async () => {
        installServer();
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());
        expect(screen.getByTestId("letter-index-A").props.accessibilityState.disabled).toBe(
            false,
        );
        expect(screen.getByTestId("letter-index-B").props.accessibilityState.disabled).toBe(
            false,
        );
        expect(screen.getByTestId("letter-index-Z").props.accessibilityState.disabled).toBe(
            true,
        );
        expect(screen.getByTestId("letter-index-#").props.accessibilityState.disabled).toBe(
            true,
        );
    });

    it("shows skeleton rows while the first page loads", async () => {
        installServer();
        configurePlatform({
            fetch: (input: string | URL | Request, init?: RequestInit) =>
                new Promise((resolve) => {
                    setTimeout(() => resolve(globalThis.fetch(input, init)), 60);
                }),
        } as never);
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        expect(screen.getByTestId("contacts-loading")).toBeTruthy();
        expect(screen.getByTestId("contacts-loading").props.accessibilityLabel).toBe(
            "Loading contacts…",
        );
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());
        expect(screen.queryByTestId("contacts-loading")).toBeNull();
    });

    it("shows the offline state, retries and recovers", async () => {
        installServer();
        serverState.listOffline = true;
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contacts-error")).toBeTruthy());
        expect(screen.getByText("No internet connection.")).toBeTruthy();
        expect(screen.getByTestId("contacts-retry")).toBeTruthy();
        serverState.listOffline = false;
        await fireEvent.press(screen.getByTestId("contacts-retry"));
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());
    });

    it("shows a load error for a server failure and retries", async () => {
        installServer();
        serverState.listError = true;
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contacts-error")).toBeTruthy());
        expect(screen.getByText("Could not load the contacts.")).toBeTruthy();
        expect(screen.queryByText("No internet connection.")).toBeNull();
        serverState.listError = false;
        await fireEvent.press(screen.getByTestId("contacts-retry"));
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());
    });

    it("shows the empty organization message", async () => {
        serverState.big = false;
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/contacts/sources`, {
                status: 200,
                body: { items: SOURCES },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/contacts?`, {
                status: 200,
                body: { items: [], total: 0, letters: [], sync: null },
            })
            .install();
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contacts-empty-org")).toBeTruthy());
        expect(screen.getByText("Anyone who contacts you appears here.")).toBeTruthy();
        expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/contacts/sources`)).toHaveLength(1);
    });

    it("shows the empty channel state and requests a sync for writers", async () => {
        const server = installServer();
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("contacts-source-button"));
        await fireEvent.press(screen.getByTestId(`source-option-${EMPTY_CHANNEL}`));
        await waitFor(() => expect(screen.getByTestId("contacts-empty-channel")).toBeTruthy(), {
            timeout: 2_000,
        });
        expect(screen.getByTestId("contacts-sync")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("contacts-sync"));
        await waitFor(() => expect(screen.getByTestId("contacts-syncing")).toBeTruthy());
        expect(serverState.syncRequests).toEqual([{ integration_id: EMPTY_CHANNEL }]);
        expect(server.callsFor("POST", `/admin/v1/orgs/${ORG}/contacts/sync`)).toHaveLength(1);
    });

    it("hides the sync action for read-only users", async () => {
        installServer();
        mockSessionValue.canWrite = false;
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());
        expect(screen.queryByTestId("contacts-new-conversation")).toBeNull();
        await fireEvent.press(screen.getByTestId("contacts-source-button"));
        await fireEvent.press(screen.getByTestId(`source-option-${EMPTY_CHANNEL}`));
        await waitFor(() => expect(screen.getByTestId("contacts-empty-channel")).toBeTruthy(), {
            timeout: 2_000,
        });
        expect(screen.queryByTestId("contacts-sync")).toBeNull();
    });

    it("opens the new conversation sheet with the active contact picker and opens the personal conversation", async () => {
        const server = installServer();
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("contacts-new-conversation"));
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

    it("shows only colleagues when the server has no active contact capability", async () => {
        serverState.activeContact = false;
        const server = installServer();
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("contacts-new-conversation"));
        await screen.findByTestId("active-contact-sheet");
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-picker-person-user:lia")).toBeTruthy(),
        );
        expect(screen.queryByTestId("active-contact-picker-new-number")).toBeNull();
        expect(screen.queryByTestId("active-contact-picker-group-org")).toBeNull();
        await fireEvent.press(screen.getByTestId("active-contact-picker-person-user:lia"));
        await fireEvent.press(screen.getByTestId("active-contact-primary"));
        await waitFor(() =>
            expect(mockPush).toHaveBeenCalledWith(`/orgs/${ORG}/internal/cv_internal`),
        );
        expect(
            server.callsFor("GET", `/admin/v1/orgs/${ORG}/active-contact/targets`),
        ).toHaveLength(0);
        expect(
            server.callsFor("POST", `/admin/v1/orgs/${ORG}/active-contact/check`),
        ).toHaveLength(0);
    });

    it("shows the syncing banner while a channel list grows", async () => {
        installServer();
        serverState.shopSync = "syncing";
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("contacts-source-button"));
        await fireEvent.press(screen.getByTestId(`source-option-${SHOP}`));
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_shop_1")).toBeTruthy());
        expect(screen.getByTestId("contacts-syncing-banner")).toBeTruthy();
        expect(screen.getByText("Fetching contacts from WhatsApp…")).toBeTruthy();
    });

    it("warns about a disconnected channel with the last update date", async () => {
        installServer();
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("contacts-source-button"));
        await fireEvent.press(screen.getByTestId(`source-option-${OFFLINE_CHANNEL}`));
        await waitFor(() => expect(screen.getByTestId("contacts-disconnected")).toBeTruthy());
        expect(screen.getByText(/This channel is disconnected\. Last updated:/)).toBeTruthy();
        expect(screen.getByTestId("contacts-reconnect")).toBeTruthy();
    });

    it("opens the contact details route and restores the source, search and position on return", async () => {
        const server = installServer();
        const view = await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("contacts-source-button"));
        await fireEvent.press(screen.getByTestId(`source-option-${SHOP}`));
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_shop_1")).toBeTruthy());
        await fireEvent.changeText(screen.getByTestId("contacts-search-input"), "d");
        await waitFor(
            () =>
                expect(screen.getByTestId("contact-row-ct_shop_1")).toBeTruthy(),
            { timeout: 2_000 },
        );
        await fireEvent.press(screen.getByTestId("contact-row-ct_shop_1"));
        expect(mockPush).toHaveBeenCalledWith(`/orgs/${ORG}/contacts/ct_shop_1`);
        expect(readContactsListSnapshot(ORG)).toMatchObject({
            integrationId: SHOP,
            query: "d",
        });
        await view.unmount();

        const callsBefore = server.callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`).length;
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_shop_1")).toBeTruthy());
        expect(screen.getByTestId("contacts-source-label").props.children).toBe(
            "Fictional Shop",
        );
        expect(screen.getByTestId("contacts-search-input").props.value).toBe("d");
        const newCalls = server
            .callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`)
            .slice(callsBefore);
        expect(newCalls.some((call) => call.url.includes(`integration_id=${SHOP}`))).toBe(true);
        expect(newCalls.some((call) => call.url.includes("q=d"))).toBe(true);
    });

    it("restores the scroll position when the list mounts again", async () => {
        const server = installServer();
        serverState.big = true;
        const first = await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_big_0")).toBeTruthy());
        const list = screen.getByTestId("contacts-list");
        const scrollY = 28 + 100 * 64;
        await act(async () => {
            fireEvent.scroll(list, {
                nativeEvent: {
                    contentOffset: { x: 0, y: scrollY },
                    contentSize: { width: 390, height: 27 * 28 + 10_000 * 64 },
                    layoutMeasurement: { width: 390, height: 600 },
                },
            });
        });
        expect(screen.getByTestId("contacts-sticky-letter").props.children).toBe("A");
        expect(readContactsListSnapshot(ORG)?.scrollY).toBe(scrollY);
        await first.unmount();

        const callsBefore = server.callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`).length;
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contacts-list")).toBeTruthy());
        expect(screen.getByTestId("contacts-list").props.initialScrollIndex).toBe(101);
        await waitFor(() =>
            expect(
                server
                    .callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`)
                    .slice(callsBefore)
                    .some((call) => call.url.includes("offset=100")),
            ).toBe(true),
        );
    });

    it("keeps the sticky letter pushed by the next section while scrolling", async () => {
        installServer();
        await renderWithTheme(<ContactListScreen orgId={ORG} />);
        await waitFor(() => expect(screen.getByTestId("contact-row-ct_1")).toBeTruthy());
        const list = screen.getByTestId("contacts-list");
        const nextHeaderY = 28 + 64;
        await act(async () => {
            fireEvent.scroll(list, {
                nativeEvent: {
                    contentOffset: { x: 0, y: nextHeaderY - 10 },
                    contentSize: { width: 390, height: 4_000 },
                    layoutMeasurement: { width: 390, height: 600 },
                },
            });
        });
        expect(screen.getByTestId("contacts-sticky-letter").props.children).toBe("A");
        const stickyStyle = flattenedStyle(
            screen.getByTestId("contacts-sticky-header").props.style,
        );
        expect(stickyStyle.transform).toEqual([{ translateY: -18 }]);
        await act(async () => {
            fireEvent.scroll(list, {
                nativeEvent: {
                    contentOffset: { x: 0, y: nextHeaderY },
                    contentSize: { width: 390, height: 4_000 },
                    layoutMeasurement: { width: 390, height: 600 },
                },
            });
        });
        expect(screen.getByTestId("contacts-sticky-letter").props.children).toBe("B");
        expect(screen.getByTestId("letter-index-B").props.accessibilityState.selected).toBe(true);
        expect(screen.getByTestId("letter-index-A").props.accessibilityState.selected).toBe(false);
    });
});
