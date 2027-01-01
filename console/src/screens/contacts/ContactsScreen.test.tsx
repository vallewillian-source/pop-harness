import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createMemoryRouter, RouterProvider, useLocation } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { OrgEvent } from "../../api/events";
import type { ContactDetail, ContactItem, ContactSource, ContactSyncState } from "../../api/contacts";
import { formatContactDateTime } from "../../contacts/contactFormat";
import { contacts as enUSContacts } from "../../i18n/en-US/contacts";
import { activeContact as enUSActiveContact } from "../../i18n/en-US/activeContact";
import { contacts as ptBRContacts } from "../../i18n/pt-BR/contacts";
import { setLocale } from "../../i18n";
import { apiError, FakeServer, type Call } from "../../testing/server";
import {
    CONTACTS_PAGE_SIZE,
    CONTACTS_PARAM_CONTACT,
    CONTACTS_PARAM_INTEGRATION,
    CONTACTS_PARAM_PAGE,
    CONTACTS_UNNAMED_HINT_MIN,
    ContactsScreen,
    contactIsUnnamed,
    parseContactsPage,
} from "./ContactsScreen";

const access = vi.hoisted(() => ({ canWrite: true }));
const eventState = vi.hoisted(() => ({ events: [] as OrgEvent[] }));

vi.mock("../../session/Session", () => ({
    useSession: () => ({ canWrite: access.canWrite, canAdmin: access.canWrite }),
}));

vi.mock("../../hooks/useOrgEvents", () => ({
    useOrgEvents: () => ({ events: eventState.events }),
}));

const ORG = "org_1";
const OTHER_ORG = "org_2";
const FIRST_AT = 1764000000000;
const LAST_AT = 1764086400000;

const STORE: ContactSource = {
    integration_id: "int_store",
    label: "Store Channel",
    kind: "whatsapp",
    personal: false,
    status: "active",
    connection_state: "connected",
};

const PERSONAL: ContactSource = {
    integration_id: "int_personal",
    label: "Work phone",
    kind: "whatsapp",
    personal: true,
    status: "active",
    connection_state: "connected",
};

const ORIGIN = { integration_id: "int_store", label: "Store Channel", kind: "whatsapp" };

function makeContact(
    id: string,
    name: string,
    overrides: Partial<ContactItem> = {},
): ContactItem {
    return {
        id,
        name,
        letter: name.charAt(0).toUpperCase(),
        phone: "5511900000000",
        avatar_version: null,
        origins: [ORIGIN],
        last_contact_at: LAST_AT,
        ...overrides,
    };
}

function makeDetail(item: ContactItem): ContactDetail {
    return {
        id: item.id,
        name: item.name,
        letter: item.letter,
        phone: item.phone ?? null,
        avatar_version: item.avatar_version ?? null,
        integration_id: null,
        origins: item.origins.map((origin, index) => ({
            integration_id: origin.integration_id ?? null,
            label: origin.label,
            kind: origin.kind,
            name: index === 0 ? item.name : null,
            first_contact_at: FIRST_AT,
            last_contact_at: LAST_AT,
        })),
        first_contact_at: FIRST_AT,
        last_contact_at: item.last_contact_at,
        updated_at: LAST_AT,
        details: null,
        details_at: null,
        conversations: [],
    };
}

function makeSync(overrides: Partial<ContactSyncState> = {}): ContactSyncState {
    return {
        state: "ok",
        last_completed_at: LAST_AT,
        total: 0,
        hidden: 0,
        error_code: null,
        ...overrides,
    };
}

const ALICE = makeContact("ct_1", "Alice Novak", {
    origins: [
        ORIGIN,
        { integration_id: "int_site", label: "Site", kind: "site" },
        { integration_id: null, label: "Removed channel", kind: "whatsapp" },
    ],
});
const BRUNO = makeContact("ct_2", "Bruno Meyer", {
    phone: "5511912345678",
    origins: [
        { integration_id: "int_store", label: "Store Channel", kind: "whatsapp" },
        { integration_id: "int_site", label: "Site", kind: "site" },
    ],
});
const DORA = makeContact("ct_store_1", "Dora Park");

function lettersFor(items: readonly ContactItem[]) {
    const counts = new Map<string, number>();
    for (const item of items) counts.set(item.letter, (counts.get(item.letter) ?? 0) + 1);
    const letters: { letter: string; count: number; offset: number }[] = [];
    let offset = 0;
    const ordered = [...counts.keys()].sort((left, right) => {
        if (left === "#") return 1;
        if (right === "#") return -1;
        return left < right ? -1 : 1;
    });
    for (const letter of ordered) {
        const count = counts.get(letter) ?? 0;
        letters.push({ letter, count, offset });
        offset += count;
    }
    return letters;
}

function listingFrom(
    params: URLSearchParams,
    items: readonly ContactItem[],
    sync: ContactSyncState | null,
): { status: number; body: unknown } {
    const q = (params.get("q") ?? "").trim().toLowerCase();
    const offset = Number(params.get("offset") ?? "0");
    const limit = Number(params.get("limit") ?? "100");
    const filtered =
        q === ""
            ? items
            : items.filter(
                  (item) =>
                      item.name.toLowerCase().includes(q) ||
                      (item.phone ?? "").includes(q),
              );
    return {
        status: 200,
        body: {
            items: filtered.slice(offset, offset + limit),
            total: filtered.length,
            letters: lettersFor(filtered),
            sync,
        },
    };
}

type OrgOptions = {
    sources?: ContactSource[];
    items?: ContactItem[];
    details?: Record<string, ContactDetail | null>;
    list?: (call: Call, url: URL) => { status: number; body?: unknown };
};

function installOrg(server: FakeServer, orgId: string, options: OrgOptions = {}): void {
    const base = `/admin/v1/orgs/${orgId}/contacts`;
    server.respond("GET", `${base}/sources`, {
        status: 200,
        body: { items: options.sources ?? [STORE] },
    });
    for (const [id, detail] of Object.entries(options.details ?? {})) {
        if (detail === null) {
            server.respond(
                "GET",
                `${base}/${id}`,
                apiError(404, "not_found", "contact not found"),
            );
            continue;
        }
        server
            .respond("GET", `${base}/${id}`, { status: 200, body: detail })
            .respond("POST", `${base}/${id}/refresh`, { status: 200, body: detail });
    }
    server.respond("POST", `${base}/sync`, { status: 200, body: { requested: true } });
    const items = options.items ?? [];
    server.respond("GET", base, (call) => {
        const url = new URL(call.url, "http://localhost");
        if (options.list !== undefined) return options.list(call, url);
        const integrationId = url.searchParams.get(CONTACTS_PARAM_INTEGRATION);
        return listingFrom(
            url.searchParams,
            items,
            integrationId === null ? null : makeSync({ total: items.length }),
        );
    });
}

function activeContactRoutes(server: FakeServer, checkBodies: unknown[] = []): void {
    server
        .respond("GET", `/admin/v1/orgs/${ORG}/active-contact/targets`, {
            status: 200,
            body: { sections: [] },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/members`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("POST", `/admin/v1/orgs/${ORG}/active-contact/check`, (call) => {
            checkBodies.push(call.body);
            return {
                status: 200,
                body: {
                    contact: {
                        name: "Alice Novak",
                        phone: "+55 11 91234-5678",
                        avatar_url: null,
                    },
                    channels: [
                        {
                            integration_id: "int_store",
                            label: "Store Channel",
                            personal_line: false,
                            selected: true,
                        },
                    ],
                    existing: null,
                    assistant: null,
                    suggested: "create",
                },
            };
        });
}

function listCalls(server: FakeServer, orgId: string): Call[] {
    return server.calls.filter((call) => {
        if (call.method !== "GET") return false;
        const url = new URL(call.url, "http://localhost");
        return url.pathname === `/admin/v1/orgs/${orgId}/contacts`;
    });
}

function Where() {
    const location = useLocation();
    return <output data-testid="where">{`${location.pathname}${location.search}`}</output>;
}

function ChannelsStub() {
    return <h1>Channels screen stub</h1>;
}

function mount(server: FakeServer | null, initialEntry: string) {
    server?.install();
    const router = createMemoryRouter(
        [
            { path: "/orgs/:orgId/contacts", element: <ContactsScreen /> },
            { path: "/orgs/:orgId/channels", element: <ChannelsStub /> },
            { path: "*", element: <Where /> },
        ],
        { initialEntries: [initialEntry] },
    );
    const view = render(<RouterProvider router={router} />);
    return { router, view };
}

function paramsOf(router: ReturnType<typeof mount>["router"]): URLSearchParams {
    return new URLSearchParams(router.state.location.search);
}

async function installDeferredList(
    server: FakeServer,
    predicate: (url: string) => boolean,
): Promise<() => void> {
    server.install();
    const baseFetch = globalThis.fetch;
    let release!: () => void;
    const gate = new Promise<void>((resolve) => {
        release = resolve;
    });
    vi.stubGlobal("fetch", async (input: RequestInfo | URL, init?: RequestInit) => {
        const url =
            typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
        if (predicate(url)) await gate;
        return baseFetch(input, init);
    });
    return release;
}

beforeEach(() => {
    access.canWrite = true;
    eventState.events = [];
});

afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    access.canWrite = true;
    act(() => setLocale("en-US"));
});

describe("contact helpers", () => {
    it("parses only positive page numbers and falls back to the first page", () => {
        expect(parseContactsPage(null)).toBe(1);
        expect(parseContactsPage("")).toBe(1);
        expect(parseContactsPage("0")).toBe(1);
        expect(parseContactsPage("-2")).toBe(1);
        expect(parseContactsPage("abc")).toBe(1);
        expect(parseContactsPage("3")).toBe(3);
    });

    it("recognizes names that are only a phone number", () => {
        expect(contactIsUnnamed({ name: "Alice Novak", phone: "5511912345678" })).toBe(false);
        expect(contactIsUnnamed({ name: "+5511912345678", phone: "5511912345678" })).toBe(true);
        expect(contactIsUnnamed({ name: "(11) 91234-5678", phone: "11912345678" })).toBe(true);
        expect(contactIsUnnamed({ name: "   ", phone: "5511912345678" })).toBe(true);
        expect(contactIsUnnamed({ name: "Zoe", phone: null })).toBe(false);
    });
});

describe("ContactsScreen list", () => {
    it("defaults to the organization and shows avatar, name and origin with the extra count", async () => {
        const server = new FakeServer();
        installOrg(server, ORG, { sources: [STORE, PERSONAL], items: [ALICE, BRUNO] });
        mount(server, `/orgs/${ORG}/contacts`);

        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();
        expect(screen.getByText("Bruno Meyer")).toBeInTheDocument();
        const calls = listCalls(server, ORG);
        expect(calls).toHaveLength(1);
        const url = new URL(calls[0]!.url, "http://localhost");
        expect(url.searchParams.get(CONTACTS_PARAM_INTEGRATION)).toBeNull();
        expect(url.searchParams.get("limit")).toBe(String(CONTACTS_PAGE_SIZE));
        expect(url.searchParams.get("offset")).toBeNull();

        const user = userEvent.setup();
        await user.click(screen.getByRole("button", { name: /Contact source.*Organization contacts/ }));
        const picker = within(await screen.findByRole("dialog", { name: enUSContacts.chooseSource }));
        expect(picker.getByRole("button", { name: enUSContacts.orgOption })).toHaveAttribute("aria-pressed", "true");
        expect(picker.getByRole("heading", { name: enUSContacts.channelsGroup })).toBeVisible();
        expect(picker.getByRole("button", { name: /WhatsApp, Store Channel, Owner unavailable, Connected/ })).toBeVisible();
        expect(picker.getByRole("button", { name: /My WhatsApp/ })).toBeVisible();
        expect(picker.queryByText(PERSONAL.label)).toBeNull();
        await user.keyboard("{Escape}");
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

        const aliceRow = screen.getByRole("button", { name: "Alice Novak" }).closest("tr");
        expect(aliceRow).not.toBeNull();
        if (aliceRow === null) return;
        expect(within(aliceRow).getByText("WhatsApp · Store Channel")).toBeInTheDocument();
        expect(within(aliceRow).getByText("+2")).toBeInTheDocument();
        expect(aliceRow.querySelector(".poph-contact-avatar")?.getAttribute("data-size")).toBe(
            "36",
        );
        const brunoRow = screen.getByRole("button", { name: "Bruno Meyer" }).closest("tr");
        expect(brunoRow).not.toBeNull();
        if (brunoRow === null) return;
        expect(within(brunoRow).getByText("+1")).toBeInTheDocument();
    });

    it("switches to a channel, stores it in the URL and returns to the organization", async () => {
        const user = userEvent.setup();
        const server = new FakeServer();
        installOrg(server, ORG, {
            sources: [STORE, PERSONAL],
            items: [ALICE, BRUNO],
            list: (_call, url) => {
                const integration = url.searchParams.get(CONTACTS_PARAM_INTEGRATION);
                if (integration === "int_store") {
                    return listingFrom(url.searchParams, [DORA], makeSync({ total: 1 }));
                }
                return listingFrom(url.searchParams, [ALICE, BRUNO], null);
            },
        });
        const { router } = mount(server, `/orgs/${ORG}/contacts`);
        await screen.findByText("Alice Novak");

        await user.click(screen.getByRole("button", { name: /Contact source/ }));
        await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: /Store Channel/ }));
        expect(await screen.findByText("Dora Park")).toBeInTheDocument();
        expect(screen.queryByText("Alice Novak")).toBeNull();
        expect(paramsOf(router).get(CONTACTS_PARAM_INTEGRATION)).toBe("int_store");
        const channelCall = listCalls(server, ORG).at(-1);
        expect(channelCall).toBeDefined();
        const channelUrl = new URL(channelCall!.url, "http://localhost");
        expect(channelUrl.searchParams.get(CONTACTS_PARAM_INTEGRATION)).toBe("int_store");
        expect(channelUrl.searchParams.get("limit")).toBe("50");

        await user.click(screen.getByRole("button", { name: /Contact source/ }));
        await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: enUSContacts.orgOption }));
        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();
        expect(paramsOf(router).has(CONTACTS_PARAM_INTEGRATION)).toBe(false);
        const orgCall = listCalls(server, ORG).at(-1);
        expect(new URL(orgCall!.url, "http://localhost").searchParams.has("integration_id")).toBe(
            false,
        );
    });

    it("returns to the organization when the selected channel disappears from sources", async () => {
        const server = new FakeServer();
        installOrg(server, ORG, {
            sources: [STORE],
            items: [ALICE],
            list: (_call, url) => {
                if (url.searchParams.get(CONTACTS_PARAM_INTEGRATION) === "int_gone") {
                    return apiError(404, "not_found", "channel not found");
                }
                return listingFrom(url.searchParams, [ALICE], null);
            },
        });
        const { router } = mount(
            server,
            `/orgs/${ORG}/contacts?${CONTACTS_PARAM_INTEGRATION}=int_gone`,
        );

        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();
        expect(paramsOf(router).has(CONTACTS_PARAM_INTEGRATION)).toBe(false);
        expect(screen.getByRole("button", { name: /Contact source/ })).toHaveTextContent(enUSContacts.orgOption);
        expect(listCalls(server, ORG).at(-1)).toBeDefined();
        expect(
            new URL(listCalls(server, ORG).at(-1)!.url, "http://localhost").searchParams.has(
                CONTACTS_PARAM_INTEGRATION,
            ),
        ).toBe(false);
    });

    it("presents the server's last group first and jumps across reordered pages", async () => {
        const user = userEvent.setup();
        const server = new FakeServer();
        const items = [
            makeContact("accent", "\u00c1lex", { letter: "A" }),
            ...Array.from({ length: 49 }, (_, i) => makeContact(`b${i}`, `Blake ${i}`)),
            makeContact("last", "Zane"),
            makeContact("number", "7 Studio", { letter: "#", origins: [] }),
            makeContact("symbol", "@Shop", { letter: "#" }),
        ];
        installOrg(server, ORG, { items });
        const { router } = mount(server, `/orgs/${ORG}/contacts`);
        await screen.findByText("7 Studio");
        expect(screen.getAllByRole("rowheader").map((node) => node.textContent)).toEqual(["#", "A", "B"]);
        expect(screen.getByText(enUSContacts.noOrigins)).toBeVisible();
        expect(screen.getByText("\u00c1lex")).toBeVisible();
        expect(screen.queryByText("Blake 47")).toBeNull();
        const slider = screen.getByRole("slider");
        slider.focus();
        await user.keyboard("{End}");
        expect(await screen.findByText("Zane")).toBeVisible();
        expect(screen.getByText("Blake 47")).toBeVisible();
        expect(paramsOf(router).get("page")).toBe("2");
        expect(slider).toHaveFocus();
        await user.keyboard("{Home}");
        expect(await screen.findByText("@Shop")).toBeVisible();
        expect(paramsOf(router).has("page")).toBe(false);
    });

    it("pages 50 contacts at a time and keeps the page in the URL", async () => {
        const user = userEvent.setup();
        const many = Array.from({ length: 120 }, (_, index) =>
            makeContact(`ct_${index}`, `Person ${String(index + 1).padStart(3, "0")}`, {
                letter: "P",
            }),
        );
        const server = new FakeServer();
        installOrg(server, ORG, { items: many });
        const { router } = mount(server, `/orgs/${ORG}/contacts?${CONTACTS_PARAM_PAGE}=2`);

        expect(await screen.findByText("Person 051")).toBeInTheDocument();
        expect(screen.queryByText("Person 001")).toBeNull();
        const initialCalls = listCalls(server, ORG);
        expect(
            initialCalls.some((call) => {
                const url = new URL(call.url, "http://localhost");
                return (
                    url.searchParams.get("offset") === "50" &&
                    url.searchParams.get("limit") === String(CONTACTS_PAGE_SIZE)
                );
            }),
        ).toBe(true);
        expect(
            document.querySelector(".poph-contacts__footer > span")?.textContent,
        ).toBe("120 contacts");
        expect(screen.getByRole("navigation", { name: "Page 2 of 3" })).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: enUSContacts.pageNext }));
        expect(await screen.findByText("Person 101")).toBeInTheDocument();
        expect(paramsOf(router).get(CONTACTS_PARAM_PAGE)).toBe("3");
        expect(screen.getByRole("navigation", { name: "Page 3 of 3" })).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: enUSContacts.pagePrevious }));
        expect(await screen.findByText("Person 051")).toBeInTheDocument();
        expect(paramsOf(router).get(CONTACTS_PARAM_PAGE)).toBe("2");
    });

    it("keeps the search term out of the URL, resets the page and clears an empty result", async () => {
        const user = userEvent.setup();
        const many = Array.from({ length: 60 }, (_, index) =>
            makeContact(`ct_${index}`, `Person ${String(index + 1).padStart(3, "0")}`, {
                letter: "P",
            }),
        );
        const server = new FakeServer();
        installOrg(server, ORG, { items: many });
        const { router } = mount(server, `/orgs/${ORG}/contacts?${CONTACTS_PARAM_PAGE}=2`);
        await waitFor(() => expect(listCalls(server, ORG).length).toBeGreaterThan(0));

        const search = screen.getByRole("searchbox", { name: enUSContacts.searchLabel });
        await user.type(search, "zzz");

        expect(
            await screen.findByText(`No contacts found for “zzz”.`),
        ).toBeInTheDocument();
        expect(paramsOf(router).has(CONTACTS_PARAM_PAGE)).toBe(false);
        expect(paramsOf(router).has("q")).toBe(false);
        expect(router.state.location.search).toBe("");
        const searchCall = listCalls(server, ORG).at(-1)!;
        const searchUrl = new URL(searchCall.url, "http://localhost");
        expect(searchUrl.searchParams.get("q")).toBe("zzz");
        expect(searchUrl.searchParams.get("offset")).toBeNull();
        expect(searchUrl.searchParams.get("limit")).toBe("50");

        const noResults = screen.getByText(`No contacts found for “zzz”.`).closest(".sofa-state");
        expect(noResults).not.toBeNull();
        await user.click(within(noResults as HTMLElement).getByRole("button", { name: enUSContacts.clearSearch }));
        expect(await screen.findByText("Person 001")).toBeInTheDocument();
        expect(search).toHaveValue("");
        const cleared = new URL(listCalls(server, ORG).at(-1)!.url, "http://localhost");
        expect(cleared.searchParams.has("q")).toBe(false);
        expect(cleared.searchParams.has("offset")).toBe(false);
    });

    it("shows skeleton rows while loading", async () => {
        const server = new FakeServer();
        installOrg(server, ORG, { items: [ALICE] });
        const release = await installDeferredList(server, (url) => url.includes(`/orgs/${ORG}/contacts`));
        mount(null, `/orgs/${ORG}/contacts`);

        expect(screen.getByRole("status")).toHaveAttribute("aria-busy", "true");
        expect(screen.getByText(enUSContacts.loading)).toBeInTheDocument();
        expect(
            document.querySelectorAll(
                ".poph-contacts .poph-contact-states__skeleton-row",
            ),
        ).toHaveLength(6);

        await act(async () => {
            release();
        });
        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();
    });

    it("shows the organization empty state", async () => {
        const server = new FakeServer();
        installOrg(server, ORG, { items: [] });
        mount(server, `/orgs/${ORG}/contacts`);

        expect(await screen.findByText(enUSContacts.emptyOrg)).toBeInTheDocument();
        expect(screen.queryByRole("table")).toBeNull();
    });

    it("shows what failed and retries the list request", async () => {
        const user = userEvent.setup();
        const server = new FakeServer();
        let attempts = 0;
        installOrg(server, ORG, {
            sources: [STORE],
            items: [ALICE],
            list: (_call, url) => {
                attempts += 1;
                if (attempts === 1) {
                    return apiError(500, "internal", "Contacts are unavailable right now");
                }
                return listingFrom(url.searchParams, [ALICE], null);
            },
        });
        mount(server, `/orgs/${ORG}/contacts`);

        expect(await screen.findByText(enUSContacts.loadErrorTitle)).toBeInTheDocument();
        expect(screen.getByText("Contacts are unavailable right now")).toBeInTheDocument();
        expect(screen.getByRole("alert")).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: enUSContacts.retry }));
        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();
        expect(attempts).toBe(2);
    });

    it("shows the offline state with a retry action", async () => {
        const server = new FakeServer();
        installOrg(server, ORG, {
            sources: [STORE],
            list: () => apiError(0, "network", ""),
        });
        mount(server, `/orgs/${ORG}/contacts`);

        expect(await screen.findByText(enUSContacts.offline)).toBeInTheDocument();
        expect(screen.getByRole("button", { name: enUSContacts.retry })).toBeInTheDocument();
    });
});

describe("ContactsScreen channel states", () => {
    it("shows the empty channel state and requests synchronization for writers", async () => {
        const user = userEvent.setup();
        const server = new FakeServer();
        installOrg(server, ORG, {
            sources: [STORE],
            list: (_call, url) =>
                listingFrom(
                    url.searchParams,
                    [],
                    makeSync({ state: "never", last_completed_at: null }),
                ),
        });
        const { router } = mount(
            server,
            `/orgs/${ORG}/contacts?${CONTACTS_PARAM_INTEGRATION}=int_store`,
        );

        expect(await screen.findByText(enUSContacts.emptyChannel)).toBeInTheDocument();
        const before = listCalls(server, ORG).length;
        await user.click(screen.getByRole("button", { name: enUSContacts.syncNow }));

        await waitFor(() => expect(server.callsFor("POST", "/contacts/sync")).toHaveLength(1));
        const syncCall = server.callsFor("POST", "/contacts/sync")[0]!;
        expect(syncCall.body).toEqual({ integration_id: "int_store" });
        await waitFor(() => expect(listCalls(server, ORG).length).toBeGreaterThan(before));
        expect(paramsOf(router).get(CONTACTS_PARAM_INTEGRATION)).toBe("int_store");
    });

    it("hides synchronization and reconnection from read-only users", async () => {
        access.canWrite = false;
        const server = new FakeServer();
        const disconnected: ContactSource = { ...STORE, connection_state: "disconnected" };
        installOrg(server, ORG, {
            sources: [disconnected],
            list: (_call, url) =>
                listingFrom(url.searchParams, [], makeSync({ state: "never", last_completed_at: null })),
        });
        const first = mount(server, `/orgs/${ORG}/contacts?${CONTACTS_PARAM_INTEGRATION}=int_store`);

        expect(await screen.findByText(enUSContacts.disconnectedHint)).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: enUSContacts.syncNow })).toBeNull();
        expect(screen.queryByRole("button", { name: enUSContacts.reconnect })).toBeNull();
        first.view.unmount();

        const serverWithContact = new FakeServer();
        installOrg(serverWithContact, ORG, {
            sources: [disconnected],
            items: [ALICE],
        });
        mount(
            serverWithContact,
            `/orgs/${ORG}/contacts?${CONTACTS_PARAM_INTEGRATION}=int_store`,
        );
        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: enUSContacts.reconnect })).toBeNull();
    });

    it("shows the first synchronization state with a growing skeleton", async () => {
        const server = new FakeServer();
        installOrg(server, ORG, {
            sources: [STORE],
            list: (_call, url) =>
                listingFrom(url.searchParams, [], makeSync({ state: "syncing", total: 0 })),
        });
        mount(server, `/orgs/${ORG}/contacts?${CONTACTS_PARAM_INTEGRATION}=int_store`);

        expect(await screen.findByText(enUSContacts.syncing)).toBeInTheDocument();
        expect(
            document.querySelectorAll(
                ".poph-contacts .poph-contact-states__skeleton-row",
            ),
        ).toHaveLength(6);
        expect(screen.queryByRole("button", { name: enUSContacts.syncNow })).toBeNull();
    });

    it("warns about a disconnected channel with the last update date and offers reconnection", async () => {
        const user = userEvent.setup();
        const server = new FakeServer();
        const disconnected: ContactSource = { ...STORE, connection_state: "disconnected" };
        installOrg(server, ORG, {
            sources: [disconnected],
            items: [ALICE],
        });
        const { router } = mount(
            server,
            `/orgs/${ORG}/contacts?${CONTACTS_PARAM_INTEGRATION}=int_store`,
        );

        const alert = await screen.findByRole("alert");
        const date = formatContactDateTime(LAST_AT, "en-US");
        await waitFor(() =>
            expect(alert).toHaveTextContent(enUSContacts.disconnected.replace("{date}", date)),
        );
        await user.click(screen.getByRole("button", { name: enUSContacts.reconnect }));
        expect(
            await screen.findByRole("heading", { name: "Channels screen stub" }),
        ).toBeInTheDocument();
        expect(router.state.location.pathname).toBe(`/orgs/${ORG}/channels`);
    });

    it("shows the reconnect hint when many contacts have no saved name", async () => {
        const unnamed = [1, 2, 3].map((index) => {
            const phone = `551190000100${index}`;
            return makeContact(`ct_unnamed_${index}`, `+${phone}`, {
                letter: "#",
                phone,
            });
        });
        const server = new FakeServer();
        installOrg(server, ORG, {
            sources: [STORE],
            list: (_call, url) =>
                listingFrom(
                    url.searchParams,
                    unnamed,
                    makeSync({ total: unnamed.length, hidden: 4 }),
                ),
        });
        mount(server, `/orgs/${ORG}/contacts?${CONTACTS_PARAM_INTEGRATION}=int_store`);

        expect(await screen.findByText(enUSContacts.manyUnnamed)).toBeInTheDocument();
        expect(screen.getByText("4 hidden")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: enUSContacts.reconnect })).toBeInTheDocument();
        expect(CONTACTS_UNNAMED_HINT_MIN).toBeLessThanOrEqual(unnamed.length);
    });

    it("does not show the reconnect hint for a small number of unnamed contacts", async () => {
        const unnamed = [1, 2].map((index) => {
            const phone = `551190000200${index}`;
            return makeContact(`ct_unnamed_${index}`, `+${phone}`, {
                letter: "#",
                phone,
            });
        });
        const server = new FakeServer();
        installOrg(server, ORG, {
            sources: [STORE],
            list: (_call, url) => listingFrom(url.searchParams, unnamed, makeSync({ total: 2 })),
        });
        mount(server, `/orgs/${ORG}/contacts?${CONTACTS_PARAM_INTEGRATION}=int_store`);

        expect(await screen.findByText(`+${unnamed[0]!.phone}`)).toBeInTheDocument();
        expect(screen.queryByText(enUSContacts.manyUnnamed)).toBeNull();
    });
});

describe("ContactsScreen details and navigation", () => {
    it("opens details in a medium modal, keeps the contact in the URL and closes on browser back", async () => {
        const user = userEvent.setup();
        const server = new FakeServer();
        installOrg(server, ORG, {
            items: [ALICE, BRUNO],
            details: {
                [ALICE.id]: makeDetail(ALICE),
                [BRUNO.id]: makeDetail(BRUNO),
            },
        });
        const { router } = mount(server, `/orgs/${ORG}/contacts`);
        const rowButton = await screen.findByRole("button", { name: "Alice Novak" });

        await user.click(rowButton);
        const dialog = await screen.findByRole("dialog");
        expect(dialog).toHaveClass("sofa-modal--md");
        await waitFor(() =>
            expect(dialog.querySelector(".poph-contact-details__name")?.textContent).toBe(
                "Alice Novak",
            ),
        );
        expect(paramsOf(router).get(CONTACTS_PARAM_CONTACT)).toBe(ALICE.id);
        expect(paramsOf(router).has(CONTACTS_PARAM_INTEGRATION)).toBe(false);

        await act(async () => {
            await router.navigate(-1);
        });
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        expect(paramsOf(router).has(CONTACTS_PARAM_CONTACT)).toBe(false);
        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();
    });

    it("opens the new conversation modal from the contacts header", async () => {
        const user = userEvent.setup();
        const server = new FakeServer();
        installOrg(server, ORG, {
            items: [ALICE, BRUNO],
            details: { [ALICE.id]: makeDetail(ALICE), [BRUNO.id]: makeDetail(BRUNO) },
        });
        activeContactRoutes(server);
        mount(server, `/orgs/${ORG}/contacts`);

        await screen.findByRole("button", { name: "Alice Novak" });
        await user.click(screen.getByRole("button", { name: enUSContacts.newConversation }));

        expect(
            await screen.findByRole("dialog", { name: enUSActiveContact.title }),
        ).toBeInTheDocument();
    });

    it("hides the new conversation button from a reader", async () => {
        access.canWrite = false;
        const server = new FakeServer();
        installOrg(server, ORG, { items: [ALICE] });
        mount(server, `/orgs/${ORG}/contacts`);

        await screen.findByRole("button", { name: "Alice Novak" });
        expect(
            screen.queryByRole("button", { name: enUSContacts.newConversation }),
        ).toBeNull();
    });

    it("opens the new conversation modal from the detail modal with the contact selected", async () => {
        const user = userEvent.setup();
        const checkBodies: unknown[] = [];
        const server = new FakeServer();
        installOrg(server, ORG, {
            items: [ALICE, BRUNO],
            details: { [ALICE.id]: makeDetail(ALICE), [BRUNO.id]: makeDetail(BRUNO) },
        });
        activeContactRoutes(server, checkBodies);
        mount(server, `/orgs/${ORG}/contacts`);

        await user.click(await screen.findByRole("button", { name: "Alice Novak" }));
        const detailDialog = await screen.findByRole("dialog", { name: "Alice Novak" });
        await waitFor(() =>
            expect(detailDialog.querySelector(".poph-contact-details__name")?.textContent).toBe(
                "Alice Novak",
            ),
        );
        await user.click(
            within(detailDialog).getByRole("button", { name: enUSContacts.newConversation }),
        );

        const activeDialog = await screen.findByRole("dialog", {
            name: enUSActiveContact.title,
        });
        expect(
            await within(activeDialog).findByRole("button", { name: enUSActiveContact.change }),
        ).toBeInTheDocument();
        expect(checkBodies).toHaveLength(1);
        expect(checkBodies[0]).toMatchObject({
            target: { kind: "contact", id: ALICE.id },
        });

        await user.click(within(activeDialog).getByRole("button", { name: enUSActiveContact.cancel }));
        await waitFor(() =>
            expect(screen.queryByRole("dialog", { name: enUSActiveContact.title })).toBeNull(),
        );
        expect(screen.getByRole("dialog", { name: "Alice Novak" })).toBeInTheDocument();
    });

    it("creates from the contact detail and opens the personal conversation with the focus request", async () => {
        const user = userEvent.setup();
        const checkBodies: unknown[] = [];
        const server = new FakeServer();
        installOrg(server, ORG, {
            items: [ALICE],
            details: { [ALICE.id]: makeDetail(ALICE) },
        });
        activeContactRoutes(server, checkBodies);
        server.respond("POST", `/admin/v1/orgs/${ORG}/active-contact`, {
            status: 201,
            body: { conversation_id: "conv_new", outcome: "created", personal: true },
        });
        const { router } = mount(server, `/orgs/${ORG}/contacts`);

        await user.click(await screen.findByRole("button", { name: "Alice Novak" }));
        const detailDialog = await screen.findByRole("dialog", { name: "Alice Novak" });
        await waitFor(() =>
            expect(detailDialog.querySelector(".poph-contact-details__name")?.textContent).toBe(
                "Alice Novak",
            ),
        );
        await user.click(
            within(detailDialog).getByRole("button", { name: enUSContacts.newConversation }),
        );
        const activeDialog = await screen.findByRole("dialog", {
            name: enUSActiveContact.title,
        });
        expect(
            await within(activeDialog).findByRole("button", { name: enUSActiveContact.change }),
        ).toBeInTheDocument();

        await user.click(within(activeDialog).getByRole("button", { name: enUSActiveContact.open }));

        await waitFor(() =>
            expect(router.state.location.pathname).toBe("/orgs/org_1/inbox/internal/line/conv_new"),
        );
        expect(router.state.location.state).toEqual({ focusComposer: true });
        const opens = server.calls.filter(
            (call) =>
                call.method === "POST" &&
                call.url.endsWith(`/admin/v1/orgs/${ORG}/active-contact`),
        );
        expect(opens).toHaveLength(1);
        expect(opens[0]?.body).toMatchObject({
            target: { kind: "contact", id: ALICE.id },
            destination: { kind: "personal" },
        });
    });

    it("shows the not found state when a direct link points to an invisible contact", async () => {
        const server = new FakeServer();
        installOrg(server, ORG, {
            items: [ALICE],
            details: { ct_hidden: null },
        });
        const { router } = mount(
            server,
            `/orgs/${ORG}/contacts?${CONTACTS_PARAM_CONTACT}=ct_hidden`,
        );

        const dialog = await screen.findByRole("dialog");
        expect(await within(dialog).findByText(enUSContacts.notFoundTitle)).toBeInTheDocument();
        expect(within(dialog).getByText(enUSContacts.notFoundDescription)).toBeInTheDocument();
        expect(within(dialog).queryByText("Alice Novak")).toBeNull();
        expect(paramsOf(router).get(CONTACTS_PARAM_CONTACT)).toBe("ct_hidden");
    });

    it("moves through rows with the arrow keys, opens with Enter and closes on Escape", async () => {
        const user = userEvent.setup();
        const server = new FakeServer();
        installOrg(server, ORG, {
            items: [ALICE, BRUNO],
            details: {
                [ALICE.id]: makeDetail(ALICE),
                [BRUNO.id]: makeDetail(BRUNO),
            },
        });
        const { router } = mount(server, `/orgs/${ORG}/contacts`);
        const first = await screen.findByRole("button", { name: "Alice Novak" });
        const second = screen.getByRole("button", { name: "Bruno Meyer" });
        first.focus();

        await user.keyboard("{ArrowDown}");
        expect(second).toHaveFocus();
        await user.keyboard("{ArrowUp}");
        expect(first).toHaveFocus();
        await user.keyboard("{ArrowDown}");
        await user.keyboard("{Enter}");

        const dialog = await screen.findByRole("dialog", { name: "Bruno Meyer" });
        await waitFor(() =>
            expect(dialog.querySelector(".poph-contact-details__name")?.textContent).toBe(
                "Bruno Meyer",
            ),
        );
        expect(paramsOf(router).get(CONTACTS_PARAM_CONTACT)).toBe(BRUNO.id);

        await user.keyboard("{Escape}");
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        expect(paramsOf(router).has(CONTACTS_PARAM_CONTACT)).toBe(false);
        await waitFor(() =>
            expect(screen.getByRole("button", { name: "Bruno Meyer" })).toHaveFocus(),
        );
    });

    it("does not mix contacts when the organization changes", async () => {
        const server = new FakeServer();
        const orgOneContact = makeContact("ct_a", "Alice Novak");
        const orgTwoContact = makeContact("ct_b", "Bruno Meyer");
        installOrg(server, ORG, { sources: [STORE], items: [orgOneContact] });
        installOrg(server, OTHER_ORG, { sources: [STORE], items: [orgTwoContact] });
        const { router } = mount(server, `/orgs/${ORG}/contacts`);
        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();

        const release = await installDeferredList(server, (url) =>
            url.includes(`/orgs/${OTHER_ORG}/`),
        );
        await act(async () => {
            await router.navigate(`/orgs/${OTHER_ORG}/contacts`);
        });

        expect(screen.queryByText("Alice Novak")).toBeNull();
        expect(screen.getByText(enUSContacts.loading)).toBeInTheDocument();

        await act(async () => {
            release();
        });
        expect(await screen.findByText("Bruno Meyer")).toBeInTheDocument();
        expect(screen.queryByText("Alice Novak")).toBeNull();
        const lastCall = listCalls(server, OTHER_ORG).at(-1);
        expect(lastCall).toBeDefined();
        expect(new URL(lastCall!.url, "http://localhost").pathname).toBe(
            `/admin/v1/orgs/${OTHER_ORG}/contacts`,
        );
    });

    it("renders the screen in Brazilian Portuguese", async () => {
        act(() => setLocale("pt-BR"));
        const server = new FakeServer();
        installOrg(server, ORG, { sources: [STORE], items: [] });
        mount(server, `/orgs/${ORG}/contacts`);

        expect(await screen.findByText(ptBRContacts.emptyOrg)).toBeInTheDocument();
        expect(
            screen.getByRole("heading", { level: 1, name: ptBRContacts.title }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: new RegExp(ptBRContacts.sourceLabel) }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("searchbox", { name: ptBRContacts.searchLabel }),
        ).toBeInTheDocument();
        expect(screen.getByPlaceholderText(ptBRContacts.searchPlaceholder)).toBeInTheDocument();
    });
});
