import { useEffect, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { GuardChangesProvider, useGuardChanges } from "../GuardChanges";
import { OrgSwitchError } from "../../session/organization";
import { ThemeProvider } from "../../ui/theme";
import { ConsoleModeProvider } from "./mode";
import { translate } from "../../i18n";
import { AppSidebarRail } from "./AppSidebarRail";
import { UiConfigProvider } from "../../ui/UiConfigProvider";
import { DEFAULT_UI_CONFIG, type UiConfig } from "../../ui/config";
import type { HomeCounts } from "./homeData";
import type { ShellNavDepartment } from "./nav";

type TestSession = {
    scope: "org" | "global";
    kind: "human" | "token";
    role: "owner" | "admin" | "manager" | "operator" | "viewer" | "service" | null;
    orgs: { id: string; name: string }[];
    user: { display_name: string } | null;
};

type TestMembership = { tenantId: string; name: string; current: boolean };

const state = vi.hoisted(() => ({
    session: {
        scope: "org",
        kind: "human",
        role: "manager",
        orgs: [{ id: "org_1", name: "Clinica Aurora" }],
        user: { display_name: "Marina Souza" },
    } as TestSession,
    canAdmin: false,
    memberships: [
        { tenantId: "org_1", name: "Clinica Aurora", current: true },
    ] as TestMembership[],
    switching: false,
    switchOrganization: async (): Promise<void> => undefined,
    onOrgSwitchError: (_kind: string): void => undefined,
    moduleDiscoveries: {} as Record<string, { status: string }>,
    popFlowAvailable: false,
}));

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: state.session,
        canAdmin: state.canAdmin,
        signOut: () => undefined,
        memberships: state.memberships,
        switching: state.switching,
        switchOrganization: state.switchOrganization,
    }),
}));

vi.mock("../../extensions/modules/ModuleProvider", () => ({
    useModules: () => ({
        orgId: "org_1",
        enabled: Object.keys(state.moduleDiscoveries).length > 0,
        discoveries: state.moduleDiscoveries,
        getDiscovery: (moduleId: string) => state.moduleDiscoveries[moduleId] ?? null,
        refresh: () => undefined,
        request: async () => {
            throw new Error("disabled");
        },
        moduleLoader: async () => {
            throw new Error("disabled");
        },
        openCase: async () => undefined,
    }),
}));

vi.mock("../../extensions/popFlow", () => ({
    usePopFlow: () => ({ available: state.popFlowAvailable }),
}));

vi.mock("../health", () => ({
    useHealth: () => ({
        health: { status: "ok", version: "1.0.0" },
        disconnected: false,
        degraded: false,
    }),
}));

vi.mock("./homeData", () => ({
    useHomeData: () => ({ data: null, loading: false, error: null, updatedAt: null }),
    homeReadiness: () => ({
        activeAgents: 1,
        aiConfigured: true,
        aiConnected: true,
        channelConnected: true,
        testDone: true,
        latestTestFailed: false,
        done: {},
        pending: [],
    }),
}));

const COUNTS: HomeCounts = { agents: 3, knowledge: 2, channels: 1 };

function build(
    config: UiConfig = DEFAULT_UI_CONFIG,
    unreadCount = 0,
    onToggleAssistant = () => undefined,
    departments: readonly ShellNavDepartment[] = [],
    path = "/orgs/org_1/inicio",
    assistantOpen = false,
    onOpenInvite?: (inviteId: string) => void,
    onCreateDepartment?: () => void,
) {
    vi.stubGlobal(
        "fetch",
        vi.fn(
            async () =>
                new Response(JSON.stringify(config), {
                    status: 200,
                    headers: { "Content-Type": "application/json" },
                }),
        ),
    );
    return render(
        <MemoryRouter initialEntries={[path]}>
            <ThemeProvider>
                <ConsoleModeProvider>
                    <GuardChangesProvider>
                        <UiConfigProvider initialConfig={config}>
                            <AppSidebarRail
                                orgId="org_1"
                                counts={COUNTS}
                                unreadCount={unreadCount}
                                departments={departments}
                                onOpenShortcuts={() => undefined}
                                assistantOpen={assistantOpen}
                                onToggleAssistant={onToggleAssistant}
                                onOpenInvite={onOpenInvite}
                                onCreateDepartment={onCreateDepartment}
                                onOrgSwitchError={state.onOrgSwitchError}
                            />
                        </UiConfigProvider>
                    </GuardChangesProvider>
                </ConsoleModeProvider>
            </ThemeProvider>
        </MemoryRouter>,
    );
}

function nav() {
    return screen.getByRole("navigation", { name: "Console navigation" });
}

function labels() {
    return Array.from(document.querySelectorAll(".poph-navrail__item .poph-navrail__text")).map(
        (node) => node.textContent,
    );
}

beforeEach(() => {
    window.localStorage.clear();
    window.localStorage.setItem("poph-console.rail", "expanded");
    window.localStorage.setItem("poph-console.mode", "essential");
    state.session = {
        scope: "org",
        kind: "human",
        role: "manager",
        orgs: [{ id: "org_1", name: "Clinica Aurora" }],
        user: { display_name: "Marina Souza" },
    };
    state.canAdmin = false;
    state.memberships = [{ tenantId: "org_1", name: "Clinica Aurora", current: true }];
    state.switching = false;
    state.switchOrganization = vi.fn(async () => undefined);
    state.onOrgSwitchError = vi.fn();
    state.moduleDiscoveries = {};
    state.popFlowAvailable = false;
});

afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
    window.localStorage.clear();
});

describe("AppSidebarRail notification prompt", () => {
    it("anchors the compact prompt above the account area on the Inbox", async () => {
        vi.stubGlobal("Notification", {
            permission: "default",
            requestPermission: vi.fn(async () => "default"),
        });
        build(DEFAULT_UI_CONFIG, 0, () => undefined, [], "/orgs/org_1/inbox");

        const prompt = await screen.findByRole("dialog", {
            name: translate("notifications.promptTitle"),
        });
        const area = document.querySelector(".poph-navrail__account-area");
        expect(area?.contains(prompt)).toBe(true);
        expect(area?.querySelector(".poph-rail-account")).not.toBeNull();
        expect(
            screen.getByRole("button", { name: translate("notifications.promptEnable") }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: translate("notifications.promptDismiss") }),
        ).toBeInTheDocument();
    });

    it("keeps the prompt out of screens other than the Inbox", () => {
        vi.stubGlobal("Notification", {
            permission: "default",
            requestPermission: vi.fn(async () => "default"),
        });
        build(DEFAULT_UI_CONFIG, 0, () => undefined, [], "/orgs/org_1/inicio");

        expect(screen.queryByRole("dialog")).toBeNull();
        expect(screen.queryByText(translate("notifications.promptTitle"))).toBeNull();
    });
});

describe("AppSidebarRail panel", () => {
    it("renders the company header and the navigation groups in order", () => {
        build();

        expect(screen.getByText("Clinica Aurora")).toBeInTheDocument();
        expect(screen.getByText("POP Harness")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Collapse panel" })).toBeInTheDocument();
        expect(screen.getByText("MANAGEMENT")).toBeInTheDocument();
        expect(screen.queryByRole("link", { name: "Help" })).not.toBeInTheDocument();
        expect(labels()).toEqual([
            "Home",
            "Customer service",
            "Internal chats",
            "Assistants",
            "Knowledge base",
            "Channels",
            "Contacts",
            "Catalog",
            "Company",
        ]);
        expect(screen.getByRole("button", { name: translate("shell.navAssistant") })).toHaveClass(
            "poph-navrail__bot",
        );
    });

    it("keeps the inbox counter in the amber tone when it is above zero", () => {
        build(DEFAULT_UI_CONFIG, 7);

        const inbox = screen.getByRole("link", { name: /^Customer service/ });
        expect(inbox).toHaveTextContent("7");
        expect(inbox.querySelector(".poph-navrail__count--attention")).not.toBeNull();
    });

    it("renders department rows without an open-count chip and lists departments with nothing open", () => {
        build(DEFAULT_UI_CONFIG, 0, () => undefined, [
            { id: "dep_reception", name: "Reception", open: 3 },
            {
                id: "dep_sales",
                name: "Sales",
                open: 0,
                unread: 0,
                waiting: 0,
                activity: false,
            },
        ]);

        expect(screen.getByText("DEPARTMENTS")).toBeInTheDocument();
        const reception = screen.getByRole("link", { name: /^Reception/ });
        expect(reception.querySelector(".poph-navrail__count")).toBeNull();
        expect(reception.querySelector(".poph-navrail__activity")).toBeNull();
        const sales = screen.getByRole("link", { name: /^Sales/ });
        expect(sales).toHaveAttribute("href", "/orgs/org_1/inbox?department=dep_sales");
        expect(sales.querySelector(".poph-navrail__count")).toBeNull();
        expect(sales.querySelector(".poph-navrail__activity")).toBeNull();
    });

    it("limits the department rows to three and keeps the view-all link", () => {
        build(DEFAULT_UI_CONFIG, 0, () => undefined, [
            { id: "dep_alpha", name: "Alpha", open: 0 },
            { id: "dep_bravo", name: "Bravo", open: 0 },
            { id: "dep_charlie", name: "Charlie", open: 0 },
            { id: "dep_delta", name: "Delta", open: 0 },
        ]);

        const departmentLinks = document.querySelectorAll(
            'a[href^="/orgs/org_1/inbox?department="]',
        );
        expect(departmentLinks).toHaveLength(3);
        expect(screen.getByRole("link", { name: /^Alpha/ })).toBeInTheDocument();
        expect(screen.getByRole("link", { name: /^Bravo/ })).toBeInTheDocument();
        expect(screen.getByRole("link", { name: /^Charlie/ })).toBeInTheDocument();
        expect(screen.queryByRole("link", { name: /^Delta/ })).not.toBeInTheDocument();
        const viewAll = screen.getByRole("link", { name: "View all" });
        expect(viewAll).toHaveAttribute("href", "/orgs/org_1/departamentos");
    });

    it("keeps the department rows out of the rail when the caller has no visible department", () => {
        build(DEFAULT_UI_CONFIG, 0, () => undefined, []);

        expect(screen.queryByText("DEPARTMENTS")).not.toBeInTheDocument();
        expect(screen.queryByRole("link", { name: /^Sales/ })).not.toBeInTheDocument();
    });

    it("marks the selected department and leaves the conversations row inactive", () => {
        build(
            DEFAULT_UI_CONFIG,
            0,
            () => undefined,
            [{ id: "dep_reception", name: "Reception", open: 3 }],
            "/orgs/org_1/inbox?department=dep_reception",
        );

        expect(screen.getByRole("link", { name: /^Reception/ })).toHaveAttribute(
            "aria-current",
            "page",
        );
        expect(screen.getByRole("link", { name: /^Customer service/ })).not.toHaveAttribute(
            "aria-current",
        );
    });

    it("marks the current route and leaves the assistant toggle without the active style", () => {
        build();

        const home = screen.getByRole("link", { name: "Home" });
        expect(home).toHaveAttribute("aria-current", "page");
        const assistant = screen.getByRole("button", { name: translate("shell.navAssistant") });
        expect(assistant).toHaveAttribute("aria-pressed", "false");
        expect(assistant).not.toHaveAttribute("aria-current");
    });

    it("toggles the panel, persists the choice and keeps the labels in the DOM", async () => {
        const user = userEvent.setup();
        build();

        await user.click(screen.getByRole("button", { name: "Collapse panel" }));
        expect(nav()).toHaveClass("poph-navrail--collapsed");
        expect(window.localStorage.getItem("poph-console.rail")).toBe("collapsed");
        expect(screen.getByRole("link", { name: "Home" })).not.toHaveAttribute("title");
        expect(labels()).toContain("Knowledge base");
        expect(screen.getByRole("button", { name: "Expand panel" })).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Expand panel" }));
        expect(nav()).not.toHaveClass("poph-navrail--collapsed");
        expect(window.localStorage.getItem("poph-console.rail")).toBe("expanded");
    });

    it("keeps the Contacts link in the collapsed rail", () => {
        window.localStorage.setItem("poph-console.rail", "collapsed");
        build();

        expect(nav()).toHaveClass("poph-navrail--collapsed");
        expect(screen.getByRole("link", { name: "Contacts" })).toHaveAttribute(
            "href",
            "/orgs/org_1/contacts",
        );
        expect(labels()).toContain("Contacts");
    });

    it("toggles the panel with Ctrl Shift D", () => {
        build();

        fireEvent.keyDown(window, { key: "D", ctrlKey: true, shiftKey: true });
        expect(nav()).toHaveClass("poph-navrail--collapsed");
        expect(window.localStorage.getItem("poph-console.rail")).toBe("collapsed");

        fireEvent.keyDown(window, { key: "D", ctrlKey: true, shiftKey: true });
        expect(nav()).not.toHaveClass("poph-navrail--collapsed");
        expect(window.localStorage.getItem("poph-console.rail")).toBe("expanded");
    });

    it("starts expanded at 1441 and collapsed below it when nothing is stored", () => {
        window.localStorage.removeItem("poph-console.rail");
        vi.stubGlobal("matchMedia", () => ({ matches: true }));
        const wide = build();
        expect(nav()).not.toHaveClass("poph-navrail--collapsed");
        wide.unmount();

        window.localStorage.removeItem("poph-console.rail");
        vi.stubGlobal("matchMedia", () => ({ matches: false }));
        build();
        expect(nav()).toHaveClass("poph-navrail--collapsed");
    });

    it("shows diagnostics and the advanced group only for admins in advanced mode", () => {
        window.localStorage.setItem("poph-console.mode", "advanced");
        const first = build();
        expect(screen.queryByRole("link", { name: "Diagnostics" })).not.toBeInTheDocument();
        expect(screen.queryByText("ADVANCED")).not.toBeInTheDocument();
        first.unmount();

        state.canAdmin = true;
        build();
        expect(screen.getByRole("link", { name: "Diagnostics" })).toBeInTheDocument();
        expect(screen.getByText("ADVANCED")).toBeInTheDocument();
    });

    it("renders the configured links after a divider as external anchors", () => {
        build({
            ...DEFAULT_UI_CONFIG,
            links: [
                { label: "Documentation", url: "https://docs.example.com" },
                { label: "Status", url: "https://status.example.com" },
            ],
        });

        const documentation = screen.getByRole("link", { name: "Documentation" });
        expect(documentation).toHaveAttribute("href", "https://docs.example.com");
        expect(documentation).toHaveAttribute("target", "_blank");
        expect(documentation).toHaveAttribute("rel", "noopener noreferrer");
    });

    it("shows the POP Flow item with the default label in the first group", () => {
        state.popFlowAvailable = true;
        build({ ...DEFAULT_UI_CONFIG, pop_flow: true });

        const label = translate("navigation.popFlow");
        const link = screen.getByRole("link", { name: label });
        expect(link).toHaveAttribute("href", "/orgs/org_1/flows");
        const order = labels();
        expect(order.indexOf(label)).toBeGreaterThan(order.indexOf("Channels"));
        expect(order.indexOf(label)).toBeLessThan(order.indexOf("Catalog"));
    });

    it("shows the POP Flow item with the configured label in the management group", () => {
        state.popFlowAvailable = true;
        build({
            ...DEFAULT_UI_CONFIG,
            pop_flow: true,
            pop_flow_section: "management",
            pop_flow_label: { "en-US": "Example Flows", "pt-BR": "Exemplo" },
        });

        const link = screen.getByRole("link", { name: "Example Flows" });
        expect(link).toHaveAttribute("href", "/orgs/org_1/flows");
        expect(screen.getByText("MANAGEMENT")).toBeInTheDocument();
        const order = labels();
        expect(order.indexOf("Example Flows")).toBeGreaterThan(order.indexOf("Channels"));
        expect(order.indexOf("Example Flows")).toBeGreaterThan(order.indexOf("Company"));
        expect(order.indexOf("Example Flows")).toBeGreaterThan(order.indexOf("Catalog"));
    });

    it("opens the organisation switcher when the session can switch", async () => {
        state.session = {
            ...state.session,
            orgs: [
                { id: "org_1", name: "Clinica Aurora" },
                { id: "org_2", name: "Clinica Norte" },
            ],
        };
        state.memberships = [
            { tenantId: "org_1", name: "Clinica Aurora", current: true },
            { tenantId: "org_2", name: "Clinica Norte", current: false },
        ];
        build();

        const trigger = screen.getByRole("button", {
            name: "Switch company: Clinica Aurora",
        });
        await userEvent.click(trigger);
        expect(screen.getByRole("menuitem", { name: "Clinica Norte" })).toBeInTheDocument();
        expect(screen.queryByRole("menuitem", { name: "All companies" })).not.toBeInTheDocument();
    });

    it("shows the organisation updown only when there is more than one destination", () => {
        const single = build();
        expect(document.querySelector(".poph-navrail__updown")).toBeNull();
        single.unmount();

        state.session = {
            ...state.session,
            orgs: [
                { id: "org_1", name: "Clinica Aurora" },
                { id: "org_2", name: "Clinica Norte" },
            ],
        };
        state.memberships = [
            { tenantId: "org_1", name: "Clinica Aurora", current: true },
            { tenantId: "org_2", name: "Clinica Norte", current: false },
        ];
        build();
        expect(document.querySelector(".poph-navrail__updown")).not.toBeNull();
    });

    it("uses the chevrons-up-down glyph on the account trigger", () => {
        state.session = {
            ...state.session,
            orgs: [
                { id: "org_1", name: "Clinica Aurora" },
                { id: "org_2", name: "Clinica Norte" },
            ],
        };
        state.memberships = [
            { tenantId: "org_1", name: "Clinica Aurora", current: true },
            { tenantId: "org_2", name: "Clinica Norte", current: false },
        ];
        build();

        const paths = (selector: string) =>
            Array.from(document.querySelectorAll(`${selector} path`)).map((node) =>
                node.getAttribute("d"),
            );

        expect(paths(".poph-rail-account__chevron")).toEqual([
            "m7 15 5 5 5-5",
            "m7 9 5-5 5 5",
        ]);
        expect(paths(".poph-rail-account__chevron")).toEqual(
            paths(".poph-navrail__updown"),
        );
    });

    it("lists all companies for a global session and stays static with a single organisation", () => {
        state.session = { ...state.session, scope: "global", kind: "token", user: null };
        const global = build();
        fireEvent.click(screen.getByRole("button", { name: "Switch company: Clinica Aurora" }));
        expect(screen.getByRole("menuitem", { name: "All companies" })).toBeInTheDocument();
        expect(screen.getByText("Global token · Available")).toBeInTheDocument();
        global.unmount();

        state.session = { ...state.session, scope: "org" };
        build();
        expect(
            screen.queryByRole("button", { name: "Switch company: Clinica Aurora" }),
        ).not.toBeInTheDocument();
        expect(screen.getByText("Clinica Aurora")).toBeInTheDocument();
    });

    it("shows the account card with the session name and role", () => {
        build();

        expect(
            screen.getByRole("button", { name: "Marina Souza · Account menu" }),
        ).toBeInTheDocument();
        expect(screen.getByText("Marina Souza")).toBeInTheDocument();
        expect(screen.getByText("Manager · Available")).toBeInTheDocument();
    });

    it("exposes the panel search and opens the palette with Ctrl K", () => {
        build();

        const field = screen.getByRole("combobox");
        expect(field).toHaveAttribute("placeholder", "Quick search");
        fireEvent.keyDown(window, { key: "k", ctrlKey: true });
        const palette = screen.getByRole("dialog");
        expect(within(palette).getByRole("combobox")).toHaveFocus();
    });

    it("opens search from the collapsed search field without expanding the panel", async () => {
        build();
        const user = userEvent.setup();
        await user.click(screen.getByRole("button", { name: "Collapse panel" }));
        expect(nav()).toHaveClass("poph-navrail--collapsed");

        await user.click(
            screen.getByRole("combobox", {
                name: "Search organizations, screens, and commands",
            }),
        );
        const palette = await screen.findByRole("dialog");
        expect(within(palette).getByRole("combobox")).toHaveFocus();
        expect(nav()).toHaveClass("poph-navrail--collapsed");
        expect(window.localStorage.getItem("poph-console.rail")).toBe("collapsed");
    });

    it("opens search with Ctrl K while collapsed without expanding the panel", async () => {
        window.localStorage.setItem("poph-console.rail", "collapsed");
        build();
        expect(nav()).toHaveClass("poph-navrail--collapsed");

        fireEvent.keyDown(window, { key: "k", ctrlKey: true });

        const palette = await screen.findByRole("dialog");
        expect(within(palette).getByRole("combobox")).toHaveFocus();
        expect(nav()).toHaveClass("poph-navrail--collapsed");
        expect(window.localStorage.getItem("poph-console.rail")).toBe("collapsed");
    });

    it("calls the assistant toggle without changing the page", async () => {
        const onToggle = vi.fn();
        build(DEFAULT_UI_CONFIG, 0, onToggle);

        await userEvent.click(screen.getByRole("button", { name: translate("shell.navAssistant") }));
        expect(onToggle).toHaveBeenCalledTimes(1);
    });

    it("names a collapsed row through the tooltip after 400 ms", () => {
        vi.useFakeTimers();
        window.localStorage.setItem("poph-console.rail", "collapsed");
        build(DEFAULT_UI_CONFIG, 7);

        const inbox = screen.getByRole("link", { name: /^Customer service/ });
        const trigger = inbox.closest(".poph-navrail__tip");
        expect(trigger).not.toBeNull();
        if (trigger === null) return;
        const tip = () =>
            Array.from(document.querySelectorAll<HTMLElement>(".sofa-tooltip")).find(
                (node) => node.textContent?.startsWith("Customer service") === true,
            );
        expect(tip()).toHaveAttribute("data-closed", "");

        fireEvent.mouseEnter(trigger);
        act(() => {
            vi.advanceTimersByTime(399);
        });
        expect(tip()).toHaveAttribute("data-closed", "");

        act(() => {
            vi.advanceTimersByTime(1);
        });
        expect(tip()).not.toHaveAttribute("data-closed");
        expect(tip()).toHaveTextContent("Customer service");
        expect(tip()).toHaveTextContent("7 unread");
    });

    it("draws the POP Harness seal when no logo is configured", () => {
        build(DEFAULT_UI_CONFIG);

        expect(document.querySelector(".poph-navrail__brand-image")).toHaveAttribute(
            "src",
            "/brand/pop-harness-seal.svg",
        );
    });

    it("draws the bundled configured-brand seal instead of the configured logo", () => {
        const custom = build({
            ...DEFAULT_UI_CONFIG,
            logo_url: "https://cdn.example.com/brand.png",
        });
        expect(document.querySelector(".poph-navrail__brand-image")).toHaveAttribute(
            "src",
            "/brand/pop-atende-seal.png",
        );
        expect(
            document.querySelector('img[src="https://cdn.example.com/brand.png"]'),
        ).toBeNull();
        custom.unmount();
    });

    it("keeps the POP Harness seal in the collapsed rail without a configured logo", () => {
        window.localStorage.setItem("poph-console.rail", "collapsed");
        build(DEFAULT_UI_CONFIG);

        expect(nav()).toHaveClass("poph-navrail--collapsed");
        expect(document.querySelector(".poph-navrail__brand-image")).toHaveAttribute(
            "src",
            "/brand/pop-harness-seal.svg",
        );
    });

    it("keeps the configured-brand seal in the collapsed rail", () => {
        window.localStorage.setItem("poph-console.rail", "collapsed");
        build({
            ...DEFAULT_UI_CONFIG,
            logo_url: "https://cdn.example.com/brand.png",
        });

        expect(nav()).toHaveClass("poph-navrail--collapsed");
        expect(document.querySelector(".poph-navrail__brand-image")).toHaveAttribute(
            "src",
            "/brand/pop-atende-seal.png",
        );
        expect(
            document.querySelector('img[src="https://cdn.example.com/brand.png"]'),
        ).toBeNull();
    });

    it("keeps the footer to the assistant toggle and the account card", () => {
        build();

        const foot = document.querySelector(".poph-navrail__foot");
        expect(foot?.querySelector(".poph-navrail__bot")).not.toBeNull();
        expect(foot?.querySelector(".poph-rail-account")).not.toBeNull();
        expect(foot?.querySelector(".poph-navrail__status")).toBeNull();
        expect(foot?.querySelector(".poph-mode-chip")).toBeNull();
    });

    it("paints the assistant toggle as open without the page active fill", () => {
        build(DEFAULT_UI_CONFIG, 0, () => undefined, [], "/orgs/org_1/inicio", true);

        const bot = screen.getByRole("button", { name: translate("shell.navAssistant") });
        expect(bot).toHaveClass("poph-navrail__bot--open");
        expect(bot).not.toHaveClass("poph-navrail__item--active");
        expect(bot).toHaveAttribute("aria-pressed", "true");
    });

    it("never paints a chip when the count is zero", () => {
        build();

        expect(
            screen
                .getByRole("link", { name: "Customer service" })
                .querySelector(".poph-navrail__count"),
        ).toBeNull();
    });

    it("renders a pending invite as a highlighted row that opens the modal without navigating", async () => {
        const onOpenInvite = vi.fn();
        build(
            DEFAULT_UI_CONFIG,
            0,
            () => undefined,
            [{ id: "dep_reception", name: "Reception", open: 0, inviteId: "inv_1" }],
            "/orgs/org_1/inicio",
            false,
            onOpenInvite,
        );

        const invite = screen.getByRole("button", { name: "Reception" });
        expect(invite).toHaveClass("poph-navrail__item--invite");
        expect(invite).toHaveTextContent("Invite");
        expect(screen.queryByRole("link", { name: /^Reception/ })).not.toBeInTheDocument();

        await userEvent.click(invite);
        expect(onOpenInvite).toHaveBeenCalledWith("inv_1");
    });

    it("prioritises the amber waiting chip over the unread and open chips", () => {
        build(DEFAULT_UI_CONFIG, 0, () => undefined, [
            { id: "dep_reception", name: "Reception", open: 9, unread: 4, waiting: 2 },
        ]);

        const reception = screen.getByRole("link", { name: /^Reception/ });
        expect(reception).toHaveTextContent("2");
        expect(reception.querySelector(".poph-navrail__count--attention")).not.toBeNull();
    });

    it("falls back to the unread chip and then to the activity dot", () => {
        const unread = build(DEFAULT_UI_CONFIG, 0, () => undefined, [
            { id: "dep_reception", name: "Reception", open: 9, unread: 4 },
        ]);
        const reception = screen.getByRole("link", { name: /^Reception/ });
        expect(reception).toHaveTextContent("4");
        expect(reception.querySelector(".poph-navrail__count--attention")).toBeNull();
        unread.unmount();

        build(DEFAULT_UI_CONFIG, 0, () => undefined, [
            { id: "dep_reception", name: "Reception", open: 9, unread: 0, activity: true },
        ]);
        const open = screen.getByRole("link", { name: /^Reception/ });
        expect(open.querySelector(".poph-navrail__count")).toBeNull();
        expect(open.querySelector(".poph-navrail__activity")).not.toBeNull();
    });

    it("shows the activity dot when there is no chip, and lists a quiet department without signals", () => {
        const activity = build(DEFAULT_UI_CONFIG, 0, () => undefined, [
            { id: "dep_reception", name: "Reception", open: 0, activity: true },
        ]);
        const reception = screen.getByRole("link", { name: /^Reception/ });
        expect(reception.querySelector(".poph-navrail__activity")).not.toBeNull();
        expect(reception.querySelector(".poph-navrail__count")).toBeNull();
        activity.unmount();

        build(DEFAULT_UI_CONFIG, 0, () => undefined, [
            {
                id: "dep_sales",
                name: "Sales",
                open: 0,
                unread: 0,
                waiting: 0,
                activity: false,
            },
        ]);
        const sales = screen.getByRole("link", { name: /^Sales/ });
        expect(sales).toHaveAttribute("href", "/orgs/org_1/inbox?department=dep_sales");
        expect(sales.querySelector(".poph-navrail__count")).toBeNull();
        expect(sales.querySelector(".poph-navrail__activity")).toBeNull();
    });

    it("keeps the signals in the collapsed rail", () => {
        window.localStorage.setItem("poph-console.rail", "collapsed");
        build(DEFAULT_UI_CONFIG, 0, () => undefined, [
            { id: "dep_reception", name: "Reception", open: 0, waiting: 3 },
        ]);

        const reception = screen.getByRole("link", { name: /^Reception/ });
        const chip = reception.querySelector(".poph-navrail__count");
        expect(chip).not.toBeNull();
        expect(chip).toHaveClass("poph-navrail__count--attention");
        expect(reception.closest(".poph-navrail--collapsed")).not.toBeNull();
    });

    it("names a collapsed waiting department as waiting instead of unread", () => {
        vi.useFakeTimers();
        window.localStorage.setItem("poph-console.rail", "collapsed");
        build(DEFAULT_UI_CONFIG, 0, () => undefined, [
            { id: "dep_reception", name: "Reception", open: 3, unread: 0, waiting: 3 },
        ]);

        const reception = screen.getByRole("link", { name: /^Reception/ });
        const trigger = reception.closest(".poph-navrail__tip");
        expect(trigger).not.toBeNull();
        if (trigger === null) return;
        const tip = () =>
            Array.from(document.querySelectorAll<HTMLElement>(".sofa-tooltip")).find(
                (node) => node.textContent?.startsWith("Reception") === true,
            );

        fireEvent.mouseEnter(trigger);
        act(() => {
            vi.advanceTimersByTime(400);
        });
        expect(tip()).toHaveTextContent("3 waiting");
        expect(tip()).not.toHaveTextContent("unread");
    });

    it("marks a collapsed invite with the compact info chip", () => {
        window.localStorage.setItem("poph-console.rail", "collapsed");
        build(DEFAULT_UI_CONFIG, 0, () => undefined, [
            { id: "dep_reception", name: "Reception", open: 0, inviteId: "inv_1" },
        ]);

        const invite = screen.getByRole("button", { name: "Reception" });
        expect(invite.querySelector(".poph-navrail__invite-mark")).not.toBeNull();
    });

    it("shows the new department button only with the admin permission", async () => {
        const onCreate = vi.fn();
        const manager = build(
            DEFAULT_UI_CONFIG,
            0,
            () => undefined,
            [{ id: "dep_reception", name: "Reception", open: 2 }],
            "/orgs/org_1/inicio",
            false,
            undefined,
            onCreate,
        );
        expect(
            screen.queryByRole("button", { name: "New department" }),
        ).not.toBeInTheDocument();
        manager.unmount();

        state.canAdmin = true;
        build(
            DEFAULT_UI_CONFIG,
            0,
            () => undefined,
            [{ id: "dep_reception", name: "Reception", open: 2 }],
            "/orgs/org_1/inicio",
            false,
            undefined,
            onCreate,
        );
        await userEvent.click(screen.getByRole("button", { name: "New department" }));
        expect(onCreate).toHaveBeenCalledTimes(1);
    });

    it("keeps the departments header and its button for an admin without departments", () => {
        state.canAdmin = true;
        build(
            DEFAULT_UI_CONFIG,
            0,
            () => undefined,
            [],
            "/orgs/org_1/inicio",
            false,
            undefined,
            vi.fn(),
        );

        expect(screen.getByText("DEPARTMENTS")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "New department" })).toBeInTheDocument();
    });

    it("hides the management group from an operator and keeps their departments", () => {
        state.session = { ...state.session, role: "operator" };
        state.canAdmin = false;
        build(
            DEFAULT_UI_CONFIG,
            0,
            () => undefined,
            [{ id: "dep_reception", name: "Reception", open: 2 }],
            "/orgs/org_1/inicio",
            false,
            undefined,
            vi.fn(),
        );

        expect(screen.getByRole("link", { name: /^Reception/ })).toBeInTheDocument();
        expect(screen.queryByText("MANAGEMENT")).not.toBeInTheDocument();
        expect(
            screen.queryByRole("button", { name: "New department" }),
        ).not.toBeInTheDocument();
    });

    it("does not offer the new department button to a viewer", () => {
        state.session = { ...state.session, role: "viewer" };
        state.canAdmin = false;
        build(
            DEFAULT_UI_CONFIG,
            0,
            () => undefined,
            [{ id: "dep_reception", name: "Reception", open: 2 }],
            "/orgs/org_1/inicio",
            false,
            undefined,
            vi.fn(),
        );

        expect(
            screen.queryByRole("button", { name: "New department" }),
        ).not.toBeInTheDocument();
    });

    it("keeps the team entry and the users route out of the open source rail", () => {
        state.canAdmin = true;
        build();

        expect(screen.queryByRole("link", { name: "Team" })).not.toBeInTheDocument();
        expect(screen.queryByRole("link", { name: /Team/ })).not.toBeInTheDocument();
        expect(screen.queryByText("MANAGEMENT")).toBeInTheDocument();
    });

    it("shows the team entry on the users route for a human admin in the account mode", () => {
        state.canAdmin = true;
        build({ ...DEFAULT_UI_CONFIG, pop_auth: true });

        const team = screen.getByRole("link", { name: "Team" });
        expect(team).toHaveAttribute("href", "/orgs/org_1/usuarios");
        expect(team).not.toHaveAttribute("aria-current");
        expect(team.querySelector(".poph-navrail__seal svg")).not.toBeNull();
    });

    it("keeps the team entry out without the admin permission or a human session", () => {
        state.canAdmin = false;
        const manager = build({ ...DEFAULT_UI_CONFIG, pop_auth: true });
        expect(screen.queryByRole("link", { name: "Team" })).not.toBeInTheDocument();
        manager.unmount();

        state.canAdmin = true;
        state.session = { ...state.session, kind: "token", user: null };
        build({ ...DEFAULT_UI_CONFIG, pop_auth: true });
        expect(screen.queryByRole("link", { name: "Team" })).not.toBeInTheDocument();
    });

    it("marks the team entry active on the users route", () => {
        state.canAdmin = true;
        build(
            { ...DEFAULT_UI_CONFIG, pop_auth: true },
            0,
            () => undefined,
            [],
            "/orgs/org_1/usuarios",
        );

        expect(screen.getByRole("link", { name: "Team" })).toHaveAttribute(
            "aria-current",
            "page",
        );
    });

    it("renders a centered view-all link after the departments with the departments route", () => {
        build(DEFAULT_UI_CONFIG, 0, () => undefined, [
            { id: "dep_reception", name: "Reception", open: 3 },
        ]);

        const viewAll = screen.getByRole("link", { name: "View all" });
        expect(viewAll).toHaveAttribute("href", "/orgs/org_1/departamentos");
        expect(viewAll).toHaveClass("poph-navrail__viewall");
        expect(
            viewAll.compareDocumentPosition(
                screen.getByRole("link", { name: /^Reception/ }),
            ),
        ).toBe(Node.DOCUMENT_POSITION_PRECEDING);
        expect(screen.queryByRole("link", { name: "Departments" })).not.toBeInTheDocument();
    });

    it("keeps the view-all link for an admin without departments", () => {
        state.canAdmin = true;
        build(
            DEFAULT_UI_CONFIG,
            0,
            () => undefined,
            [],
            "/orgs/org_1/inicio",
            false,
            undefined,
            vi.fn(),
        );

        expect(screen.getByRole("link", { name: "View all" })).toHaveAttribute(
            "href",
            "/orgs/org_1/departamentos",
        );
    });

    it("marks the view-all link active on the departments route", () => {
        build(
            DEFAULT_UI_CONFIG,
            0,
            () => undefined,
            [{ id: "dep_reception", name: "Reception", open: 3 }],
            "/orgs/org_1/departamentos",
        );

        expect(screen.getByRole("link", { name: "View all" })).toHaveAttribute(
            "aria-current",
            "page",
        );
    });

    it("keeps the view-all link reachable and labeled in the collapsed rail", () => {
        window.localStorage.setItem("poph-console.rail", "collapsed");
        build(
            DEFAULT_UI_CONFIG,
            0,
            () => undefined,
            [{ id: "dep_reception", name: "Reception", open: 3 }],
        );

        const viewAll = screen.getByRole("link", { name: "View all" });
        expect(nav()).toHaveClass("poph-navrail--collapsed");
        expect(viewAll).toHaveAttribute("href", "/orgs/org_1/departamentos");
        expect(viewAll).toHaveClass("poph-navrail__viewall");
        expect(viewAll.querySelector(".poph-navrail__viewall-text")).toBeNull();
        expect(viewAll.querySelector("svg")).not.toBeNull();
    });
});

function twoMemberships() {
    state.session = { ...state.session, orgs: [{ id: "org_1", name: "Alpha" }] };
    state.memberships = [
        { tenantId: "tenant_b", name: "Beta", current: false },
        { tenantId: "tenant_a", name: "Alpha", current: true },
    ];
}

function DirtyProbe({ save }: { save: () => Promise<boolean> }) {
    const guard = useGuardChanges();
    const [dirty, setDirty] = useState(false);
    useEffect(() => {
        guard.register(dirty ? { dirty: true, save } : null);
    }, [dirty, guard, save]);
    return (
        <button type="button" onClick={() => setDirty(true)}>
            make dirty
        </button>
    );
}

function buildWithDirty(save: () => Promise<boolean>) {
    vi.stubGlobal(
        "fetch",
        vi.fn(
            async () =>
                new Response(JSON.stringify(DEFAULT_UI_CONFIG), {
                    status: 200,
                    headers: { "Content-Type": "application/json" },
                }),
        ),
    );
    return render(
        <MemoryRouter initialEntries={["/orgs/org_1/inicio"]}>
            <ThemeProvider>
                <ConsoleModeProvider>
                    <GuardChangesProvider>
                        <UiConfigProvider initialConfig={DEFAULT_UI_CONFIG}>
                            <AppSidebarRail
                                orgId="org_1"
                                counts={COUNTS}
                                onOpenShortcuts={() => undefined}
                                onOrgSwitchError={state.onOrgSwitchError}
                            />
                            <DirtyProbe save={save} />
                        </UiConfigProvider>
                    </GuardChangesProvider>
                </ConsoleModeProvider>
            </ThemeProvider>
        </MemoryRouter>,
    );
}

function beforeUnloadPrevented(): boolean {
    const event = new Event("beforeunload", { cancelable: true });
    window.dispatchEvent(event);
    return event.defaultPrevented;
}

describe("organization selector for account sessions", () => {
    it("shows a single membership as a static name without a menu", () => {
        build();

        expect(
            screen.queryByRole("button", { name: "Switch company: Clinica Aurora" }),
        ).toBeNull();
        expect(screen.getByText("Clinica Aurora")).toBeInTheDocument();
        expect(document.querySelector(".poph-navrail__updown")).toBeNull();
    });

    it("sorts the menu by name and marks the current membership", async () => {
        twoMemberships();
        build();
        const user = userEvent.setup();

        await user.click(
            screen.getByRole("button", { name: "Switch company: Alpha" }),
        );

        const items = screen.getAllByRole("menuitem");
        expect(items.map((item) => item.textContent)).toEqual([
            "Alpha (current)",
            "Beta",
        ]);
        const current = screen.getByRole("menuitem", { name: "Alpha (current)" });
        expect(current).toBeDisabled();
        expect(current.querySelector("svg")).not.toBeNull();
        expect(screen.getByRole("menuitem", { name: "Beta" })).toBeEnabled();
    });

    it("switches to the chosen membership when nothing is dirty", async () => {
        twoMemberships();
        build();
        const user = userEvent.setup();

        await user.click(
            screen.getByRole("button", { name: "Switch company: Alpha" }),
        );
        await user.click(screen.getByRole("menuitem", { name: "Beta" }));

        expect(state.switchOrganization).toHaveBeenCalledTimes(1);
        expect(state.switchOrganization).toHaveBeenCalledWith("tenant_b");
        expect(state.onOrgSwitchError).not.toHaveBeenCalled();
    });

    it("selects an organization from the keyboard and closes with Escape", async () => {
        twoMemberships();
        build();
        const user = userEvent.setup();
        const trigger = screen.getByRole("button", { name: "Switch company: Alpha" });

        trigger.focus();
        await user.keyboard("{Enter}");
        expect(
            await screen.findByRole("menuitem", { name: "Beta" }),
        ).toBeInTheDocument();

        await user.keyboard("{ArrowDown}");
        await user.keyboard("{Enter}");

        await waitFor(() =>
            expect(state.switchOrganization).toHaveBeenCalledWith("tenant_b"),
        );
    });

    it("closes the menu with Escape and returns focus to the trigger", async () => {
        twoMemberships();
        build();
        const user = userEvent.setup();
        const trigger = screen.getByRole("button", { name: "Switch company: Alpha" });

        trigger.focus();
        await user.keyboard("{Enter}");
        expect(
            await screen.findByRole("menuitem", { name: "Beta" }),
        ).toBeInTheDocument();

        await user.keyboard("{Escape}");

        await waitFor(() =>
            expect(screen.queryByRole("menuitem", { name: "Beta" })).toBeNull(),
        );
        expect(trigger).toHaveFocus();
        expect(state.switchOrganization).not.toHaveBeenCalled();
    });

    it("keeps the current organization when the dirty dialog is cancelled", async () => {
        twoMemberships();
        buildWithDirty(async () => true);
        const user = userEvent.setup();

        await user.click(screen.getByRole("button", { name: "make dirty" }));
        await user.click(
            screen.getByRole("button", { name: "Switch company: Alpha" }),
        );
        await user.click(screen.getByRole("menuitem", { name: "Beta" }));

        expect(screen.getByText(translate("shell.unsavedTitle"))).toBeInTheDocument();
        expect(state.switchOrganization).not.toHaveBeenCalled();

        await user.click(
            screen.getByRole("button", { name: translate("common.cancel") }),
        );

        expect(state.switchOrganization).not.toHaveBeenCalled();
        expect(screen.queryByText(translate("shell.unsavedTitle"))).toBeNull();
        expect(beforeUnloadPrevented()).toBe(true);
    });

    it("switches after discard and no longer prompts on beforeunload", async () => {
        twoMemberships();
        buildWithDirty(async () => true);
        const user = userEvent.setup();

        await user.click(screen.getByRole("button", { name: "make dirty" }));
        await user.click(
            screen.getByRole("button", { name: "Switch company: Alpha" }),
        );
        await user.click(screen.getByRole("menuitem", { name: "Beta" }));
        await user.click(
            screen.getByRole("button", { name: translate("shell.unsavedDiscard") }),
        );

        await waitFor(() =>
            expect(state.switchOrganization).toHaveBeenCalledWith("tenant_b"),
        );
        expect(beforeUnloadPrevented()).toBe(false);
    });

    it("disables the trigger while a switch is in flight", () => {
        twoMemberships();
        state.switching = true;
        build();

        expect(
            screen.getByRole("button", { name: "Switch company: Alpha" }),
        ).toBeDisabled();
    });

    it("reports a refused switch and allows a retry from the current organization", async () => {
        twoMemberships();
        state.switchOrganization = vi.fn(async () => {
            throw new OrgSwitchError("not-a-member");
        });
        build();
        const user = userEvent.setup();
        const trigger = screen.getByRole("button", { name: "Switch company: Alpha" });

        await user.click(trigger);
        await user.click(screen.getByRole("menuitem", { name: "Beta" }));

        await waitFor(() =>
            expect(state.onOrgSwitchError).toHaveBeenCalledWith("not-a-member"),
        );
        expect(trigger).toBeEnabled();
        expect(
            screen.getByRole("button", { name: "Switch company: Alpha" }),
        ).toBeInTheDocument();

        await user.click(trigger);
        await user.click(screen.getByRole("menuitem", { name: "Beta" }));

        await waitFor(() =>
            expect(state.switchOrganization).toHaveBeenCalledTimes(2),
        );
    });

    it("opens the same menu from the brand seal in the collapsed panel", async () => {
        twoMemberships();
        window.localStorage.setItem("poph-console.rail", "collapsed");
        build();
        const user = userEvent.setup();

        await user.click(
            screen.getByRole("button", { name: "Switch company: Alpha" }),
        );

        expect(screen.getByRole("menuitem", { name: "Alpha (current)" })).toBeInTheDocument();
        expect(screen.getByRole("menuitem", { name: "Beta" })).toBeInTheDocument();
    });

    it("keeps the collapsed seal static with a single membership", () => {
        window.localStorage.setItem("poph-console.rail", "collapsed");
        build();

        expect(
            screen.queryByRole("button", { name: "Switch company: Clinica Aurora" }),
        ).toBeNull();
        expect(document.querySelector(".poph-navrail__brand-image")).not.toBeNull();
    });
});

describe("AppSidebarRail configured modules", () => {
    const MODULE: UiConfig["modules"][number] = {
        id: "sample-mod",
        route: "samples",
        label: { "en-US": "Samples" },
        icon: "grid",
        assets: "/_sample-mod/",
        api: "/v1/sample-mod/",
        credential: "session",
    };

    function moduleConfig(): UiConfig {
        return { ...DEFAULT_UI_CONFIG, modules: [MODULE] };
    }

    it("renders a ready module after the built-in items", () => {
        state.moduleDiscoveries = { "sample-mod": { status: "ready" } };
        build(moduleConfig());

        const link = screen.getByRole("link", { name: "Samples" });
        expect(link).toHaveAttribute("href", "/orgs/org_1/samples");
        expect(labels()).toEqual([
            "Home",
            "Customer service",
            "Internal chats",
            "Assistants",
            "Knowledge base",
            "Channels",
            "Contacts",
            "Samples",
            "Catalog",
            "Company",
        ]);
    });

    it("renders a ready management module inside the management group", () => {
        state.moduleDiscoveries = { "sample-mod": { status: "ready" } };
        build({
            ...moduleConfig(),
            modules: [{ ...MODULE, section: "management" }],
        });

        expect(screen.getByText("MANAGEMENT")).toBeInTheDocument();
        expect(screen.getByRole("link", { name: "Samples" })).toHaveAttribute(
            "href",
            "/orgs/org_1/samples",
        );
        expect(labels()).toEqual([
            "Home",
            "Customer service",
            "Internal chats",
            "Assistants",
            "Knowledge base",
            "Channels",
            "Contacts",
            "Catalog",
            "Company",
            "Samples",
        ]);
    });

    it("marks the ready module active on its route and below it", () => {
        state.moduleDiscoveries = { "sample-mod": { status: "ready" } };
        build(
            moduleConfig(),
            0,
            () => undefined,
            [],
            "/orgs/org_1/samples/deep/item",
        );

        expect(screen.getByRole("link", { name: "Samples" })).toHaveAttribute(
            "aria-current",
            "page",
        );
        expect(screen.getByRole("link", { name: "Home" })).not.toHaveAttribute(
            "aria-current",
        );
    });

    it.each(["probing", "unavailable", "denied", "disabled"])(
        "hides the module item while its discovery is %s",
        (status) => {
            state.moduleDiscoveries = { "sample-mod": { status } };
            build(moduleConfig());

            expect(screen.queryByRole("link", { name: "Samples" })).not.toBeInTheDocument();
            expect(labels()).not.toContain("Samples");
        },
    );

    it("keeps the ready module in the collapsed rail", () => {
        window.localStorage.setItem("poph-console.rail", "collapsed");
        state.moduleDiscoveries = { "sample-mod": { status: "ready" } };
        build(moduleConfig());

        expect(nav()).toHaveClass("poph-navrail--collapsed");
        expect(screen.getByRole("link", { name: "Samples" })).toBeInTheDocument();
        expect(labels()).toContain("Samples");
    });

    it("renders no module item when no module is configured", () => {
        state.moduleDiscoveries = { "sample-mod": { status: "ready" } };
        build();

        expect(screen.queryByRole("link", { name: "Samples" })).not.toBeInTheDocument();
        expect(labels()).toEqual([
            "Home",
            "Customer service",
            "Internal chats",
            "Assistants",
            "Knowledge base",
            "Channels",
            "Contacts",
            "Catalog",
            "Company",
        ]);
    });
});
