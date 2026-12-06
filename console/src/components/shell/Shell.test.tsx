import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { SessionProvider } from "../../session/Session";
import { GuardChangesProvider } from "../GuardChanges";
import { ThemeProvider } from "../../ui/theme";
import { FakeServer } from "../../testing/server";
import { Shell } from "./Shell";

const orgEvents = vi.hoisted(() => ({
    current: {
        events: [] as {
            id: number;
            kind: string;
            conversationId: string | null;
            data: Record<string, unknown>;
        }[],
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

function prepareSession() {
    window.sessionStorage.setItem(
        KEY_SESSION,
        JSON.stringify({ token: "pophg_test", scope: "global", orgs: ORGS }),
    );
}

function server() {
    return new FakeServer()
        .respond("GET", "/healthz", { status: 200, body: HEALTH })
        .respond("GET", "/admin/v1/orgs/org_1/agents", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1/departments", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1/conversations/department-counts", {
            status: 200,
            body: { departments: [] },
        })
        .respond("GET", "/admin/v1/orgs/org_1", { status: 200, body: ORG })
        .respond("GET", "/admin/v1/orgs/org_1/knowledge", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", "/admin/v1/orgs/org_1/products", {
            status: 200,
            body: { items: [], next_cursor: null },
        })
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

describe("console shell home footer", () => {
    it.each(["/orgs/org_1", "/orgs/org_1/inicio"])(
        "hides the content footer on the Home route %s",
        (path) => {
            prepareSession();
            server();
            const view = render(tree(path));

            expect(screen.getByText("Screen content")).toBeInTheDocument();
            expect(view.container.querySelector(".poph-footer")).toBeNull();
        },
    );

    it("keeps the content footer on the other org routes", () => {
        prepareSession();
        server();
        const view = render(tree("/orgs/org_1/channels"));

        expect(screen.getByText("Screen content")).toBeInTheDocument();
        expect(view.container.querySelector(".poph-footer")).not.toBeNull();
    });
});
