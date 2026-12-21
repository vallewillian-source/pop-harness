import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { SessionProvider } from "../../session/Session";
import { GuardChangesProvider } from "../GuardChanges";
import { ThemeProvider } from "../../ui/theme";
import { FakeServer } from "../../testing/server";
import { Shell } from "./Shell";

type OrgEventsSnapshot = {
    events: {
        id: number;
        kind: string;
        conversationId: string | null;
        data: Record<string, unknown>;
    }[];
    lastEventId: number | null;
    unreadTotal: number;
    openGeneration?: number;
};

const orgEvents = vi.hoisted(() => ({
    current: {
        events: [],
        lastEventId: null,
        unreadTotal: 0,
        openGeneration: 0,
    } as OrgEventsSnapshot,
}));

vi.mock("../../hooks/useOrgEvents", () => ({
    useOrgEvents: () => ({
        events: orgEvents.current.events,
        lastEventId: orgEvents.current.lastEventId,
        unread: {},
        unreadTotal: orgEvents.current.unreadTotal,
        status: "open",
        error: null,
        openGeneration: orgEvents.current.openGeneration,
        resetUnread: () => undefined,
        seedUnread: () => undefined,
    }),
}));

const KEY_SESSION = "poph-console.sessao";

const ORGS = [{ id: "org_1", name: "Old Shop", slug: "old-shop", status: "active" }];
const ORG = ORGS[0];
const HEALTH = {
    status: "ok",
    version: "0.4.2",
    uptime_seconds: 10,
    databases: { harness: 1, rag: 1 },
};
const DEPARTMENTS = {
    items: [
        {
            id: "dep_reception",
            org_id: "org_1",
            name: "Reception",
            description: "",
            status: "active",
            version: 1,
            created_at: 1,
            updated_at: 1,
        },
        {
            id: "dep_sales",
            org_id: "org_1",
            name: "Sales",
            description: "",
            status: "active",
            version: 1,
            created_at: 1,
            updated_at: 1,
        },
    ],
    next_cursor: null,
};

function prepareSession() {
    window.sessionStorage.setItem(
        KEY_SESSION,
        JSON.stringify({ token: "pophg_test", scope: "global", orgs: ORGS }),
    );
}

type DepartmentCountsFixture = {
    departments: Array<{
        department_id: string;
        open: number;
        unread: number;
        waiting?: number;
        activity?: boolean;
    }>;
};

function server(
    counts: DepartmentCountsFixture = {
        departments: [{ department_id: "dep_reception", open: 3, unread: 2 }],
    },
    unread = () => 0,
    personalUnread = () => 0,
    internalItems: Array<{ unread: number }> = [],
) {
    return new FakeServer()
        .respond("GET", "/healthz", { status: 200, body: HEALTH })
        .respond("GET", "line=personal&line_owner=me", () => ({
            status: 200,
            body: {
                items: [],
                next_cursor: null,
                counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: personalUnread(), closed: 0 },
            },
        }))
        .respond("GET", "/admin/v1/orgs/org_1/conversations?limit=1&line=company", () => ({
            status: 200,
            body: {
                items: [],
                next_cursor: null,
                counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: unread(), closed: 0 },
            },
        }))
        .respond("GET", "/admin/v1/orgs/org_1/internal-conversations", {
            status: 200,
            body: { items: internalItems, next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1/agents", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1/departments", {
            status: 200,
            body: DEPARTMENTS,
        })
        .respond("GET", "/admin/v1/orgs/org_1/conversations/department-counts", {
            status: 200,
            body: counts,
        })
        .respond("GET", "/admin/v1/orgs/org_1/integrations", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1", { status: 200, body: ORG })
        .install();
}

function tree(path: string) {
    return (
        <MemoryRouter initialEntries={[path]}>
            <ThemeProvider>
                <SessionProvider>
                    <GuardChangesProvider>
                        <Shell>
                            <p>Screen content</p>
                        </Shell>
                    </GuardChangesProvider>
                </SessionProvider>
            </ThemeProvider>
        </MemoryRouter>
    );
}

beforeEach(() => {
    window.localStorage.setItem("poph-console.rail", "expanded");
    orgEvents.current = { events: [], lastEventId: null, unreadTotal: 0 };
});

afterEach(() => {
    window.sessionStorage.removeItem(KEY_SESSION);
    window.localStorage.removeItem("poph-console.rail");
    vi.unstubAllGlobals();
});

describe("console shell department counters", () => {
    it("renders the structure departments in the rail and keeps the counter for the one with counts", async () => {
        prepareSession();
        server().install();

        render(tree("/orgs/org_1/inbox"));

        const reception = await screen.findByRole("link", { name: /^Reception/ });
        await waitFor(() => expect(reception).toHaveTextContent("2"));
        const sales = await screen.findByRole("link", { name: /^Sales/ });
        expect(sales).toHaveAttribute("href", "/orgs/org_1/inbox?department=dep_sales");
        expect(sales.querySelector(".poph-navrail__count")).toBeNull();
        expect(sales.querySelector(".poph-navrail__activity")).toBeNull();
        expect(screen.getByText("DEPARTMENTS")).toBeInTheDocument();
    });

    it("shows only the activity dot for a read open department conversation", async () => {
        prepareSession();
        server({
            departments: [
                {
                    department_id: "dep_reception",
                    open: 1,
                    unread: 0,
                    waiting: 0,
                    activity: true,
                },
            ],
        }).install();

        render(tree("/orgs/org_1/inbox"));

        const reception = await screen.findByRole("link", { name: /^Reception/ });
        await waitFor(() =>
            expect(reception.querySelector(".poph-navrail__activity")).not.toBeNull(),
        );
        expect(reception.querySelector(".poph-navrail__count")).toBeNull();
    });

    it("refreshes the counters when the feed reports a new message", async () => {
        prepareSession();
        const fake = server().install();
        const view = render(tree("/orgs/org_1/inbox"));

        await screen.findByRole("link", { name: /^Reception/ });
        await waitFor(() =>
            expect(
                fake.callsFor("GET", "/conversations/department-counts"),
            ).toHaveLength(1),
        );

        orgEvents.current = {
            events: [
                {
                    id: 1,
                    kind: "message.created",
                    conversationId: "conv_1",
                    data: { direction: "in" },
                },
            ],
            lastEventId: 1,
            unreadTotal: 1,
        };
        view.rerender(tree("/orgs/org_1/inbox"));

        await waitFor(() =>
            expect(
                fake.callsFor("GET", "/conversations/department-counts"),
            ).toHaveLength(2),
        );
    });

    it("refreshes counters and unread once when the event stream opens again", async () => {
        prepareSession();
        const fake = server().install();
        const view = render(tree("/orgs/org_1/inbox"));

        await screen.findByRole("link", { name: /^Reception/ });
        await waitFor(() =>
            expect(
                fake.callsFor("GET", "/conversations/department-counts"),
            ).toHaveLength(1),
        );
        await waitFor(() =>
            expect(fake.callsFor("GET", "line=company")).toHaveLength(1),
        );

        orgEvents.current = {
            events: [],
            lastEventId: null,
            unreadTotal: 0,
            openGeneration: 2,
        };
        view.rerender(tree("/orgs/org_1/inbox"));

        await waitFor(() =>
            expect(
                fake.callsFor("GET", "/conversations/department-counts"),
            ).toHaveLength(2),
        );
        await waitFor(() =>
            expect(fake.callsFor("GET", "line=company")).toHaveLength(2),
        );
        await new Promise((resolve) => setTimeout(resolve, 150));
        expect(fake.callsFor("GET", "/conversations/department-counts")).toHaveLength(2);
        expect(fake.callsFor("GET", "line=company")).toHaveLength(2);
    });

    it("refreshes the counters when the feed reports an assignment", async () => {
        prepareSession();
        const fake = server().install();
        const view = render(tree("/orgs/org_1/inbox"));

        await screen.findByRole("link", { name: /^Reception/ });
        await waitFor(() =>
            expect(
                fake.callsFor("GET", "/conversations/department-counts"),
            ).toHaveLength(1),
        );

        orgEvents.current = {
            events: [
                {
                    id: 1,
                    kind: "assignment.changed",
                    conversationId: "conv_1",
                    data: { department_id: "dep_reception" },
                },
            ],
            lastEventId: 1,
            unreadTotal: 0,
        };
        view.rerender(tree("/orgs/org_1/inbox"));

        await waitFor(() =>
            expect(
                fake.callsFor("GET", "/conversations/department-counts"),
            ).toHaveLength(2),
        );
    });

    it("refreshes the counters when the route changes to the inbox", async () => {
        prepareSession();
        const fake = server().install();
        const user = userEvent.setup();
        render(tree("/orgs/org_1/structure"));

        await waitFor(() =>
            expect(
                fake.callsFor("GET", "/conversations/department-counts"),
            ).toHaveLength(1),
        );

        await user.click(screen.getByRole("link", { name: "Customer service" }));

        await waitFor(() =>
            expect(
                fake.callsFor("GET", "/conversations/department-counts"),
            ).toHaveLength(2),
        );
    });
});

describe("console shell conversation menu badge", () => {
    it("shows the server count of conversations with unread instead of the event replay total", async () => {
        prepareSession();
        orgEvents.current = { events: [], lastEventId: null, unreadTotal: 9 };
        server(undefined, () => 4).install();

        render(tree("/orgs/org_1/inbox"));

        const link = await screen.findByRole("link", { name: /^Customer service/ });
        await waitFor(() => expect(link).toHaveTextContent("4"));
        expect(link).not.toHaveTextContent("9");
    });

    it("refreshes the menu badge and department chips after a read event", async () => {
        prepareSession();
        let unread = 0;
        const fake = server(undefined, () => unread).install();
        const view = render(tree("/orgs/org_1/inbox"));

        await screen.findByRole("link", { name: /^Customer service/ });
        await waitFor(() =>
            expect(
                fake.callsFor("GET", "line=company"),
            ).toHaveLength(1),
        );
        await waitFor(() =>
            expect(
                fake.callsFor("GET", "/conversations/department-counts"),
            ).toHaveLength(1),
        );

        unread = 2;
        orgEvents.current = {
            events: [
                {
                    id: 1,
                    kind: "read.updated",
                    conversationId: "conv_1",
                    data: { actor_id: "user:actor_1" },
                },
            ],
            lastEventId: 1,
            unreadTotal: 0,
        };
        view.rerender(tree("/orgs/org_1/inbox"));

        await waitFor(() =>
            expect(fake.callsFor("GET", "line=company")).toHaveLength(2),
        );
        await waitFor(() =>
            expect(
                fake.callsFor("GET", "/conversations/department-counts"),
            ).toHaveLength(2),
        );
        const link = screen.getByRole("link", { name: /^Customer service/ });
        await waitFor(() => expect(link).toHaveTextContent("2"));
    });
});

describe("console shell avatar events", () => {
    it("ignores conversation.avatar events and does not refresh counters or unread", async () => {
        prepareSession();
        const fake = server().install();
        const view = render(tree("/orgs/org_1/inbox"));

        await screen.findByRole("link", { name: /^Reception/ });
        await waitFor(() =>
            expect(
                fake.callsFor("GET", "/conversations/department-counts"),
            ).toHaveLength(1),
        );
        await waitFor(() =>
            expect(fake.callsFor("GET", "line=company")).toHaveLength(1),
        );

        orgEvents.current = {
            events: [
                {
                    id: 1,
                    kind: "conversation.avatar",
                    conversationId: "conv_1",
                    data: { kind: "contact", version: "v2" },
                },
            ],
            lastEventId: 1,
            unreadTotal: 0,
        };
        view.rerender(tree("/orgs/org_1/inbox"));
        await new Promise((resolve) => setTimeout(resolve, 300));

        expect(
            fake.callsFor("GET", "/conversations/department-counts"),
        ).toHaveLength(1);
        expect(fake.callsFor("GET", "line=company")).toHaveLength(1);
    });
});

describe("console shell internal chats counter", () => {
    it("sums personal unread and internal unread on the Internas rail item", async () => {
        prepareSession();
        server(undefined, () => 4, () => 1, [{ unread: 2 }, { unread: 3 }]).install();

        render(tree("/orgs/org_1/inbox"));

        const internal = await screen.findByRole("link", { name: /^Internal chats/ });
        await waitFor(() => expect(internal).toHaveTextContent("6"));
        const inbox = screen.getByRole("link", { name: /^Customer service/ });
        expect(inbox).toHaveTextContent("4");
    });

    it("hides the Internas counter when personal and internal unread are zero", async () => {
        prepareSession();
        server(undefined, () => 0, () => 0, [{ unread: 0 }]).install();

        render(tree("/orgs/org_1/inbox"));

        const internal = await screen.findByRole("link", { name: /^Internal chats/ });
        await screen.findByRole("link", { name: /^Reception/ });
        expect(internal.querySelector(".poph-navrail__count")).toBeNull();
    });

    it("refreshes the Internas counter after a message.created event", async () => {
        prepareSession();
        let personal = 0;
        const fake = server(undefined, () => 0, () => personal, []).install();
        const view = render(tree("/orgs/org_1/inbox"));

        await screen.findByRole("link", { name: /^Internal chats/ });
        await waitFor(() =>
            expect(fake.callsFor("GET", "line=personal&line_owner=me")).toHaveLength(1),
        );
        await waitFor(() =>
            expect(fake.callsFor("GET", "/internal-conversations")).toHaveLength(1),
        );

        personal = 2;
        orgEvents.current = {
            events: [
                {
                    id: 1,
                    kind: "message.created",
                    conversationId: "conv_personal",
                    data: { direction: "in" },
                },
            ],
            lastEventId: 1,
            unreadTotal: 0,
        };
        view.rerender(tree("/orgs/org_1/inbox"));

        await waitFor(() =>
            expect(fake.callsFor("GET", "line=personal&line_owner=me")).toHaveLength(2),
        );
        const internal = screen.getByRole("link", { name: /^Internal chats/ });
        await waitFor(() => expect(internal).toHaveTextContent("2"));
    });
});
