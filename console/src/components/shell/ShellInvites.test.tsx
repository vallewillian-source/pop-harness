import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { SessionProvider } from "../../session/Session";
import { GuardChangesProvider } from "../GuardChanges";
import { ThemeProvider } from "../../ui/theme";
import { FakeServer } from "../../testing/server";
import { Shell } from "./Shell";

const orgEvents = vi.hoisted(() => ({
    current: {
        events: [] as { id: number; kind: string; conversationId: string | null; data: Record<string, unknown> }[],
        lastEventId: null as number | null,
        unreadTotal: 0,
    },
}));

vi.mock("../../hooks/useOrgEvents", () => ({
    useOrgEvents: () => ({
        events: orgEvents.current.events,
        lastEventId: orgEvents.current.lastEventId,
        unread: {},
        unreadTotal: orgEvents.current.unreadTotal,
        status: "open",
        error: null,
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
    ],
    next_cursor: null,
};
const INVITE = {
    id: "inv_1",
    department_id: "dep_reception",
    department_name: "Reception",
    actor_id: "user:ana",
    invited_by: "user:marina",
    created_at: 1,
};

type ServerState = { accepted: boolean; declined: boolean };

function prepareSession() {
    window.sessionStorage.setItem(
        KEY_SESSION,
        JSON.stringify({ token: "pophg_test", scope: "global", orgs: ORGS }),
    );
}

function server(state: ServerState) {
    return new FakeServer()
        .respond("GET", "/healthz", { status: 200, body: HEALTH })
        .respond("GET", "/admin/v1/orgs/org_1/agents", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1/departments", {
            status: 200,
            body: DEPARTMENTS,
        })
        .respond("GET", "/admin/v1/orgs/org_1/conversations/department-counts", () => ({
            status: 200,
            body: state.accepted
                ? {
                      departments: [
                          {
                              department_id: "dep_reception",
                              open: 1,
                              unread: 1,
                              waiting: 0,
                              activity: false,
                          },
                      ],
                  }
                : { departments: [] },
        }))
        .respond("GET", "/admin/v1/orgs/org_1/department-invites", () => ({
            status: 200,
            body: {
                invites: state.accepted || state.declined ? [] : [INVITE],
            },
        }))
        .respond("POST", "/department-invites/inv_1/accept", () => {
            state.accepted = true;
            return { status: 200, body: INVITE };
        })
        .respond("POST", "/department-invites/inv_1/decline", () => {
            state.declined = true;
            return { status: 200, body: { id: "inv_1", declined: true } };
        })
        .respond("GET", "/admin/v1/orgs/org_1/integrations", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1", { status: 200, body: ORG })
        .install();
}

function tree() {
    return (
        <MemoryRouter initialEntries={["/orgs/org_1/inbox"]}>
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

describe("console shell department invites", () => {
    it("opens the invite modal from the panel and turns the row back to normal after accepting", async () => {
        const user = userEvent.setup();
        prepareSession();
        const state: ServerState = { accepted: false, declined: false };
        const fake = server(state);

        render(tree());

        const inviteRow = await screen.findByRole("button", { name: "Reception" });
        expect(inviteRow).toHaveTextContent("Invite");

        await user.click(inviteRow);
        const dialog = await screen.findByRole("dialog", {
            name: "Invitation to Reception",
        });
        await user.click(within(dialog).getByRole("button", { name: "Accept" }));

        await waitFor(() =>
            expect(fake.callsFor("POST", "/department-invites/inv_1/accept")).toHaveLength(1),
        );
        await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
        const normalRow = await screen.findByRole("link", { name: /^Reception/ });
        expect(normalRow).not.toHaveTextContent("Invite");
        expect(screen.queryByRole("button", { name: "Reception" })).not.toBeInTheDocument();
        expect(
            fake.callsFor("GET", "/department-invites").length,
        ).toBeGreaterThanOrEqual(2);
    });

    it("removes the row after declining the invite", async () => {
        const user = userEvent.setup();
        prepareSession();
        const state: ServerState = { accepted: false, declined: false };
        const fake = server(state);

        render(tree());

        await user.click(await screen.findByRole("button", { name: "Reception" }));
        const dialog = await screen.findByRole("dialog", {
            name: "Invitation to Reception",
        });
        await user.click(within(dialog).getByRole("button", { name: "Decline" }));

        await waitFor(() =>
            expect(fake.callsFor("POST", "/department-invites/inv_1/decline")).toHaveLength(1),
        );
        await waitFor(() =>
            expect(screen.queryByRole("button", { name: "Reception" })).not.toBeInTheDocument(),
        );
        const normalRow = await screen.findByRole("link", { name: /^Reception/ });
        expect(normalRow).toHaveAttribute("href", "/orgs/org_1/inbox?department=dep_reception");
        expect(normalRow).not.toHaveTextContent("Invite");
    });
});
