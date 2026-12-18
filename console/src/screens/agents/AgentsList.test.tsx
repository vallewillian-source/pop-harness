import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import type { Agent } from "../../api/agents";
import type { OrgEvent } from "../../api/events";
import { clearAgentAvatarCache } from "../../api/agentAvatars";
import { setToken } from "../../api/client";
import { FakeServer } from "../../testing/server";
import type { AgentsOverview } from "../../components/agents/agentData";

const store = vi.hoisted(() => ({ overview: null as AgentsOverview | null }));

vi.mock("../../components/agents/agentData", async (importOriginal) => {
    const actual = await importOriginal<typeof import("../../components/agents/agentData")>();
    return { ...actual, useAgentsOverview: () => store.overview as AgentsOverview };
});

vi.mock("../../components/agents/list/useKnowledgeCounts", () => ({
    useKnowledgeCounts: () => ({}),
}));

const eventsStore = vi.hoisted(() => ({
    handler: null as ((event: OrgEvent) => void) | null,
    registrations: 0,
}));

vi.mock("../../hooks/useOrgEvents", async () => {
    const { useEffect, useRef } = await import("react");
    return {
        useOrgEvents: (
            _org: string | null,
            options: { onEvent?: (event: OrgEvent) => void },
        ) => {
            const latest = useRef(options.onEvent);
            latest.current = options.onEvent;
            useEffect(() => {
                eventsStore.handler = (event) => latest.current?.(event);
                eventsStore.registrations += 1;
                return () => {
                    eventsStore.handler = null;
                };
            }, []);
            return {
                events: [],
                lastEventId: null,
                unread: {},
                unreadTotal: 0,
                status: "open",
                error: null,
                reconnect: () => undefined,
                resetUnread: () => undefined,
                seedUnread: () => undefined,
            };
        },
    };
});

const avatarCache = vi.hoisted(() => ({ invalidate: vi.fn() }));

vi.mock("../../api/agentAvatars", async (importOriginal) => {
    const actual = await importOriginal<typeof import("../../api/agentAvatars")>();
    return {
        ...actual,
        invalidateAgentAvatar: (orgId: string, agentId: string) => {
            avatarCache.invalidate(orgId, agentId);
            actual.invalidateAgentAvatar(orgId, agentId);
        },
    };
});

import { SessionProvider } from "../../session/Session";
import { ConsoleModeProvider } from "../../components/shell/mode";
import { setLocale } from "../../i18n";
import { AgentsList } from "./AgentsList";

const ORG = "org_1";
const SESSION_KEY = "poph-console.sessao";

function prepareSession(level: "admin" | "write" | "read"): void {
    window.sessionStorage.setItem(
        SESSION_KEY,
        JSON.stringify({
            token: "pophg_test",
            scope: "global",
            orgs: [{ id: ORG, name: "Example" }],
            kind: "token",
            role: null,
            level,
            user: null,
        }),
    );
}

function agent(id: string, name: string, status = "active"): Agent {
    return {
        id,
        org_id: ORG,
        name,
        slug: id,
        description: "",
        status,
        provider: "antigravity",
        model: "model-1",
        default_department_id: null,
        human_handoff_department_id: null,
        version: 1,
        created_at: 1,
        updated_at: 1,
    };
}

function overview(agents: Agent[], overrides: Partial<AgentsOverview> = {}): AgentsOverview {
    return {
        agents,
        groups: [],
        departments: [],
        integrations: {},
        loading: false,
        error: null,
        reload: () => undefined,
        ...overrides,
    };
}

function renderList() {
    return render(
        <SessionProvider>
            <ConsoleModeProvider>
                <MemoryRouter initialEntries={[`/orgs/${ORG}/agents`]}>
                    <Routes>
                        <Route path="/orgs/:orgId/agents" element={<AgentsList />} />
                        <Route path="/orgs/:orgId/agents/new" element={<p>wizard</p>} />
                    </Routes>
                </MemoryRouter>
            </ConsoleModeProvider>
        </SessionProvider>,
    );
}

describe("assistants list header", () => {
    beforeEach(() => {
        window.localStorage.clear();
        window.sessionStorage.clear();
        prepareSession("admin");
        store.overview = overview([agent("ag_1", "Bia"), agent("ag_2", "Leo", "inactive")]);
    });

    afterEach(() => setLocale("en-US"));

    it("has a single h1 named Assistants and nothing but title, count and action", () => {
        const view = renderList();

        const headings = screen.getAllByRole("heading", { level: 1 });
        expect(headings).toHaveLength(1);
        expect(headings[0]).toHaveTextContent(/^Assistants$/);

        const header = view.container.querySelector("header.poph-page-header") as HTMLElement;
        expect(header.querySelector("p")).toBeNull();
        expect(header.querySelectorAll("button")).toHaveLength(1);
        expect(view.container.querySelector(".poph-al-toolbar__count")).toBeNull();
    });

    it("shows the total as quiet metadata with an accessible name", () => {
        renderList();

        expect(screen.getByText("2 assistants")).toBeInTheDocument();
        expect(screen.getByText("2", { selector: "[aria-hidden='true']" })).toBeInTheDocument();
    });

    it("uses the singular for one assistant", () => {
        store.overview = overview([agent("ag_1", "Bia")]);
        renderList();

        expect(screen.getByText("1 assistant")).toBeInTheDocument();
    });

    it("keeps the primary action as a button named New assistant that opens the wizard", async () => {
        renderList();

        await userEvent.click(screen.getByRole("button", { name: "New assistant" }));

        expect(screen.getByText("wizard")).toBeInTheDocument();
    });

    it("renders the pt-BR name and primary action", () => {
        setLocale("pt-BR");
        renderList();

        expect(screen.getByRole("heading", { level: 1, name: "Assistentes" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Novo assistente" })).toBeInTheDocument();
        expect(screen.queryByText(/agente/i)).not.toBeInTheDocument();
    });

    it("puts search and filters on their own row below the header", () => {
        const view = renderList();

        const header = view.container.querySelector("header.poph-page-header") as HTMLElement;
        const toolbar = view.container.querySelector(".poph-al-toolbar") as HTMLElement;
        expect(header.contains(toolbar)).toBe(false);
        expect(within(toolbar).getByRole("searchbox")).toBeInTheDocument();
        expect(within(toolbar).queryByRole("button", { name: "New assistant" })).toBeNull();
    });

    it("hides the primary action from people who cannot write", () => {
        window.sessionStorage.clear();
        prepareSession("read");
        renderList();

        expect(screen.getByRole("heading", { level: 1, name: "Assistants" })).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "New assistant" })).toBeNull();
    });

    it("hides the count and the toolbar when there are no assistants yet", () => {
        store.overview = overview([]);
        const view = renderList();

        expect(view.container.querySelector(".poph-page-header__count")).toBeNull();
        expect(view.container.querySelector(".poph-al-toolbar")).toBeNull();
        expect(screen.getByText("No assistants yet")).toBeInTheDocument();
    });
});

function avatarEvent(agentId: string, version: unknown, color: unknown): OrgEvent {
    return {
        id: 1,
        kind: "agent.avatar",
        conversationId: null,
        data: { agent_id: agentId, avatar_version: version, avatar_border_color: color },
    };
}

function ringOf(container: HTMLElement): string {
    const avatar = container.querySelector(".sofa-avatar") as HTMLElement;
    return avatar.style.getPropertyValue("--pop-screen-identity").trim();
}

function fire(event: OrgEvent): void {
    act(() => {
        eventsStore.handler?.(event);
    });
}

const createObjectURL = vi.fn();
const revokeObjectURL = vi.fn();
let objectUrlSequence = 0;

function installObjectUrls(): void {
    objectUrlSequence = 0;
    createObjectURL.mockReset();
    createObjectURL.mockImplementation(() => `blob:agent-${++objectUrlSequence}`);
    revokeObjectURL.mockReset();
    Object.defineProperty(URL, "createObjectURL", {
        configurable: true,
        writable: true,
        value: createObjectURL,
    });
    Object.defineProperty(URL, "revokeObjectURL", {
        configurable: true,
        writable: true,
        value: revokeObjectURL,
    });
}

describe("agents list agent.avatar live patch", () => {
    beforeEach(() => {
        window.localStorage.clear();
        window.sessionStorage.clear();
        prepareSession("admin");
        eventsStore.handler = null;
        eventsStore.registrations = 0;
        avatarCache.invalidate.mockClear();
        clearAgentAvatarCache();
        installObjectUrls();
        setToken("poph_test_token");
        store.overview = overview([
            { ...agent("ag_1", "Bia"), avatar_version: null, avatar_border_color: "rose" },
        ]);
    });

    afterEach(() => {
        setLocale("en-US");
        clearAgentAvatarCache();
        setToken(null);
        vi.unstubAllGlobals();
    });

    it("patches the ring live from agent.avatar without a reload", () => {
        const view = renderList();

        expect(screen.getByText("Bia")).toBeInTheDocument();
        expect(ringOf(view.container)).toBe("var(--poph-agent-ring-rose)");

        fire(avatarEvent("ag_1", null, "teal"));

        expect(ringOf(view.container)).toBe("var(--poph-agent-ring-teal)");
        expect(avatarCache.invalidate).toHaveBeenCalledWith(ORG, "ag_1");
    });

    it("patches the photo live from agent.avatar without a reload", async () => {
        const server = new FakeServer()
            .respond("GET", "/avatar", {
                status: 200,
                text: "image-bytes",
                headers: { "cache-control": "private, max-age=3600, immutable", etag: '"v1"' },
            })
            .install();
        store.overview = overview([
            { ...agent("ag_1", "Bia"), avatar_version: "v1", avatar_border_color: "rose" },
        ]);
        const view = renderList();

        await waitFor(() => {
            expect(view.container.querySelector("img")).not.toBeNull();
        });
        const firstSrc = view.container.querySelector("img")?.getAttribute("src");
        expect(firstSrc).not.toBeNull();

        fire(avatarEvent("ag_1", "v2", "teal"));

        await waitFor(() => {
            const src = view.container.querySelector("img")?.getAttribute("src");
            expect(src).not.toBeNull();
            expect(src).not.toBe(firstSrc);
        });
        expect(ringOf(view.container)).toBe("var(--poph-agent-ring-teal)");
        expect(
            server.callsFor("GET", "/avatar").some((call) => call.url.includes("?v=v2")),
        ).toBe(true);
        expect(avatarCache.invalidate).toHaveBeenCalledWith(ORG, "ag_1");
    });

    it("ignores unknown agents, malformed payloads and other kinds without patching", () => {
        const view = renderList();
        expect(ringOf(view.container)).toBe("var(--poph-agent-ring-rose)");

        fire(avatarEvent("ag_missing", "v9", "teal"));
        expect(ringOf(view.container)).toBe("var(--poph-agent-ring-rose)");
        expect(avatarCache.invalidate).toHaveBeenCalledWith(ORG, "ag_missing");

        fire(avatarEvent("ag_1", 4, "teal"));
        fire({ ...avatarEvent("ag_1", "v2", "teal"), kind: "conversation.avatar" });
        expect(ringOf(view.container)).toBe("var(--poph-agent-ring-rose)");
        expect(avatarCache.invalidate).not.toHaveBeenCalledWith(ORG, "ag_1");

        fire(avatarEvent("ag_1", null, "teal"));
        expect(ringOf(view.container)).toBe("var(--poph-agent-ring-teal)");
        expect(avatarCache.invalidate).toHaveBeenCalledWith(ORG, "ag_1");
    });

    it("cancels the events subscription on unmount and registers exactly one on remount", () => {
        const first = renderList();
        expect(eventsStore.handler).not.toBeNull();
        expect(eventsStore.registrations).toBe(1);

        first.unmount();
        expect(eventsStore.handler).toBeNull();

        renderList();
        expect(eventsStore.handler).not.toBeNull();
        expect(eventsStore.registrations).toBe(2);
    });
});
