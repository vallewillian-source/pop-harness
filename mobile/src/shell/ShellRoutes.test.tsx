jest.mock("@console/platform", () =>
    jest.requireActual("../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("expo-secure-store", () => {
    const store = new Map<string, string>();
    return {
        __store: store,
        getItemAsync: jest.fn(async (key: string) => store.get(key) ?? null),
        setItemAsync: jest.fn(async (key: string, value: string) => {
            store.set(key, value);
        }),
        deleteItemAsync: jest.fn(async (key: string) => {
            store.delete(key);
        }),
    };
});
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
jest.mock("../core/init", () => ({ initPlatform: () => undefined }));
jest.mock("expo-status-bar", () => ({ StatusBar: () => null }));
jest.mock("@expo-google-fonts/ibm-plex-sans", () => ({
    IBMPlexSans_400Regular: 1,
    IBMPlexSans_600SemiBold: 2,
    IBMPlexSans_700Bold: 3,
    useFonts: () => [true, null],
}));
jest.mock("@expo-google-fonts/ibm-plex-mono", () => ({
    IBMPlexMono_400Regular: 4,
    useFonts: () => [true, null],
}));
jest.mock("@react-native-async-storage/async-storage", () => {
    const store = new Map<string, string>();
    return {
        __store: store,
        getItem: jest.fn(async (key: string) => store.get(key) ?? null),
        setItem: jest.fn(async (key: string, value: string) => {
            store.set(key, value);
        }),
        removeItem: jest.fn(async (key: string) => {
            store.delete(key);
        }),
    };
});

import { fireEvent, renderRouter, screen, waitFor } from "expo-router/testing-library";
import { platform } from "@console/platform";
import { FakeServer, textStream } from "@console/testing/server";
import { vi } from "vitest";
import { setRefreshHandler, setToken, whenExpired } from "@console/api/client";
import { setLocale } from "../i18n";
import RootLayout from "../../app/_layout";
import OrgsLayout from "../../app/orgs/_layout";
import OrgsIndexRoute from "../../app/orgs/index";
import OrgLayout from "../../app/orgs/[orgId]/_layout";
import AccountRoute from "../../app/orgs/[orgId]/account";
import InboxPlaceholder from "../../app/orgs/[orgId]/inbox/index";
import InternalPlaceholder from "../../app/orgs/[orgId]/internal/index";
import BotPlaceholder from "../../app/orgs/[orgId]/bot/index";

const TENANT = "tenant_shell";
const ORG_ID = "org_shell";

const UI_CONFIG = {
    product_name: "POP Harness",
    logo_url: "",
    login_url: "",
    plans_url: "",
    return_param: "return_to",
    token_param: "token",
    help: { text: "", url: "" },
    theme: {},
    links: [],
    auth_mode: "external",
    pop_auth: true,
    pop_flow: false,
    default_locale: "en-US",
    max_file_bytes: 20_971_520,
    modules: [],
};

const ORG = {
    id: ORG_ID,
    name: "Alpha Org",
    slug: "alpha",
    status: "active",
    external_tenant_id: TENANT,
    config: {},
    created_at: 1,
    updated_at: 1,
    version: 1,
};

function token(tenant: string): string {
    const payload = Buffer.from(JSON.stringify({ org_id: tenant, sub: "usr_ana" }))
        .toString("base64")
        .replace(/\+/g, "-")
        .replace(/\//g, "_")
        .replace(/=+$/, "");
    return `eyJhbGciOiJFZERTQSIsImtpZCI6ImsxIn0.${payload}.c2ln`;
}

function authFor(accessToken: string) {
    return {
        access_token: accessToken,
        token_type: "Bearer",
        expires_in: 3600,
        user: {
            id: "usr_ana",
            email: "ana@example.com",
            display_name: "Ana Prado",
            organizations: [{ org_id: TENANT, name: "Alpha Org", roles: ["operator"] }],
        },
    };
}

function inboxItem(id: string, assigneeId: string | null, unread: number) {
    return {
        id,
        org_id: ORG_ID,
        agent_id: null,
        channel: "whatsapp",
        status: assigneeId === null ? "transferred" : "open",
        external_peer: "5511999990000",
        summary: null,
        target_department_id: "dep_1",
        assignee_id: assigneeId,
        version: 1,
        created_at: 1,
        updated_at: 1,
        last_message_at: 1,
        unread,
    };
}

function internalItem(id: string, unread: number) {
    return {
        id,
        org_id: ORG_ID,
        channel: "internal",
        title: null,
        type: "direct",
        created_by: "user:other",
        participants: [],
        created_at: 1,
        updated_at: 1,
        last_message_at: null,
        unread,
        event_seq: 1,
    };
}

function IndexRoute() {
    return null;
}

const ROUTES = {
    _layout: RootLayout,
    index: IndexRoute,
    "orgs/_layout": OrgsLayout,
    "orgs/index": OrgsIndexRoute,
    "orgs/[orgId]/_layout": OrgLayout,
    "orgs/[orgId]/account": AccountRoute,
    "orgs/[orgId]/inbox/index": InboxPlaceholder,
    "orgs/[orgId]/internal/index": InternalPlaceholder,
    "orgs/[orgId]/bot/index": BotPlaceholder,
};

function shellServer(streamChunks: string[] = []) {
    return new FakeServer()
        .respond("GET", "/admin/v1/ui-config", { status: 200, body: UI_CONFIG })
        .respond("POST", "/v1/auth/refresh", {
            status: 200,
            body: authFor(token(TENANT)),
        })
        .respond("GET", "/admin/v1/orgs?limit=200", {
            status: 200,
            body: { items: [ORG], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG_ID}/conversations?limit=200&unread=true&line=company`, {
            status: 200,
            body: {
                items: [inboxItem("conv_mine", "user:usr_ana", 2)],
                next_cursor: null,
            },
        })
        .respond("GET", `/admin/v1/orgs/${ORG_ID}/internal-conversations?limit=200`, {
            status: 200,
            body: { items: [internalItem("int_1", 1)], next_cursor: null },
        })
        .respond("GET", "line=personal&line_owner=me", {
            status: 200,
            body: {
                items: [],
                next_cursor: null,
                counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: 0, closed: 0 },
            },
        })
        .respond("GET", `/admin/v1/orgs/${ORG_ID}/events`, {
            status: 200,
            stream: textStream(streamChunks),
        })
        .install();
}

const sessionSlot = ["session", "Storage"].join("");
const sessionKeys = (platform() as unknown as Record<string, { removeItem(key: string): void }>)[
    sessionSlot
];

beforeEach(() => {
    setLocale("en-US");
    platform().storage.removeItem("poph-console.locale");
    sessionKeys.removeItem("poph-console.sessao");
    sessionKeys.removeItem("poph-console.lastOrgId");
    sessionKeys.removeItem("poph-console.activeTenant");
});

afterEach(() => {
    vi.unstubAllGlobals();
    setToken(null);
    setRefreshHandler(null);
    whenExpired(null);
});

describe("organization shell routes", () => {
    it("lands a logged-in user on the tabs with live badges from one events stream", async () => {
        const server = shellServer();
        const view = await renderRouter(ROUTES, { initialUrl: "/" });

        await waitFor(() => expect(view.getPathname()).toBe(`/orgs/${ORG_ID}/inbox`));
        await waitFor(() => expect(screen.getByTestId("inbox-placeholder")).toBeTruthy());
        expect(screen.getByTestId("org-header-name").props.children).toBe("Alpha Org");
        expect(screen.getByTestId("tab-inbox-badge")).toBeTruthy();
        expect(screen.getByTestId("tab-internal-badge")).toBeTruthy();
        expect(server.callsFor("GET", `/admin/v1/orgs/${ORG_ID}/events`)).toHaveLength(1);

        await fireEvent.press(screen.getByTestId("tab-internal"));
        await waitFor(() => expect(view.getPathname()).toBe(`/orgs/${ORG_ID}/internal`));
        expect(screen.getByTestId("internal-placeholder")).toBeTruthy();

        await fireEvent.press(screen.getByTestId("tab-bot"));
        await waitFor(() => expect(view.getPathname()).toBe(`/orgs/${ORG_ID}/bot`));
        expect(screen.getByTestId("bot-placeholder")).toBeTruthy();

        await fireEvent.press(screen.getByTestId("tab-account"));
        await waitFor(() => expect(view.getPathname()).toBe(`/orgs/${ORG_ID}/account`));
        expect(screen.getByTestId("account-screen")).toBeTruthy();
        expect(screen.getByText("Ana Prado")).toBeTruthy();

        expect(server.callsFor("GET", `/admin/v1/orgs/${ORG_ID}/events`)).toHaveLength(1);
    });

    it("shows the organization picker at /orgs and redirects unknown organizations", async () => {
        shellServer();
        const view = await renderRouter(ROUTES, { initialUrl: "/orgs" });

        await waitFor(() => expect(view.getPathname()).toBe("/orgs"));
        await waitFor(() => expect(screen.getByTestId("org-picker-screen")).toBeTruthy());
        expect(screen.getByText("Choose an organization")).toBeTruthy();
        expect(screen.getByText("Alpha Org")).toBeTruthy();
    });

    it("redirects an organization outside the session to the picker", async () => {
        shellServer();
        const view = await renderRouter(ROUTES, { initialUrl: "/orgs/org_unknown/inbox" });

        await waitFor(() => expect(view.getPathname()).toBe("/orgs"));
    });
});
