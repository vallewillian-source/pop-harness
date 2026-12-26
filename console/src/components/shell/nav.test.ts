import { describe, expect, it } from "vitest";
import { IconCalendar, IconGrid, IconUsers } from "@sofacoding/sofa-ui";
import type { UiModuleConfig } from "../../ui/config";
import { IconAddressBook } from "./icons";
import {
    allowedShellNav,
    DEPARTMENT_NAV_LIMIT,
    departmentNavItems,
    isShellNavActive,
    moduleNavItems,
    POP_FLOW_NAV_ITEM,
    popFlowNavItem,
    shellRoute,
    SHELL_NAV,
    SHELL_NAV_ADVANCED,
    visibleShellNav,
} from "./nav";

const DEPARTMENTS = SHELL_NAV.find((item) => item.id === "departments");
const USERS = SHELL_NAV.find((item) => item.id === "users");
const DIAGNOSTICS = SHELL_NAV_ADVANCED.find((item) => item.id === "diagnostics");
const INBOX = SHELL_NAV.find((item) => item.id === "inbox");

describe("shell navigation", () => {
    it("points the inbox item to its route and keeps the conversation routes active", () => {
        expect(shellRoute("inbox", "org_1")).toBe("/orgs/org_1/inbox");
        expect(INBOX).toBeDefined();
        if (INBOX === undefined) return;
        expect(INBOX.counter).toBe("inbox");
        expect(isShellNavActive(INBOX, "/orgs/org_1/inbox", "org_1")).toBe(true);
        expect(isShellNavActive(INBOX, "/orgs/org_1/inbox/conv_1", "org_1")).toBe(true);
        expect(isShellNavActive(INBOX, "/orgs/org_1/inbox/internal", "org_1")).toBe(false);
        expect(isShellNavActive(INBOX, "/orgs/org_1/inbox/internal/line/conv_1", "org_1")).toBe(
            false,
        );
        expect(isShellNavActive(INBOX, "/orgs/org_1/agents", "org_1")).toBe(false);
    });

    it("gives the internal chats their own item, active on the internal routes", () => {
        const internal = SHELL_NAV.find((item) => item.id === "internal");
        expect(internal).toBeDefined();
        if (internal === undefined) return;
        expect(internal.counter).toBe("internal");
        expect(shellRoute("internal", "org_1")).toBe("/orgs/org_1/inbox/internal");
        expect(isShellNavActive(internal, "/orgs/org_1/inbox/internal", "org_1")).toBe(true);
        expect(isShellNavActive(internal, "/orgs/org_1/inbox/internal/conv_1", "org_1")).toBe(
            true,
        );
        expect(
            isShellNavActive(internal, "/orgs/org_1/inbox/internal/line/conv_1", "org_1"),
        ).toBe(true);
        expect(isShellNavActive(internal, "/orgs/org_1/inbox", "org_1")).toBe(false);
    });

    it("points the departments item to the new route and keeps it out of the sidebar", () => {
        expect(shellRoute("departments", "org_1")).toBe("/orgs/org_1/departamentos");
        expect(DEPARTMENTS).toBeDefined();
        if (DEPARTMENTS === undefined) return;
        expect(DEPARTMENTS.hidden).toBe(true);
        expect(visibleShellNav(SHELL_NAV).some((item) => item.id === "departments")).toBe(false);
    });

    it("points the users item to the account screen with the team label and icon", () => {
        expect(shellRoute("users", "org_1")).toBe("/orgs/org_1/usuarios");
        expect(USERS).toBeDefined();
        if (USERS === undefined) return;
        expect(USERS.labelKey).toBe("shell.navTeam");
        expect(USERS.icon).toBe(IconUsers);
        expect(USERS.seal).toBe("membros");
        expect(USERS.section).toBe(3);
        expect(USERS.requiresAdmin).toBe(true);
        expect(USERS.requiresPopAuth).toBe(true);
        expect(USERS.hidden).not.toBe(true);
    });

    it("adds Contacts right after Channels with its own address book icon", () => {
        expect(shellRoute("contacts", "org_1")).toBe("/orgs/org_1/contacts");
        const contacts = SHELL_NAV.find((item) => item.id === "contacts");
        expect(contacts).toBeDefined();
        if (contacts === undefined) return;
        expect(contacts.labelKey).toBe("contacts.title");
        expect(contacts.icon).toBe(IconAddressBook);
        expect(contacts.section).toBe(1);
        expect(contacts.seal).toBe("contatos");
        expect(contacts.counter).toBeUndefined();
        expect(isShellNavActive(contacts, "/orgs/org_1/contacts", "org_1")).toBe(true);
        expect(isShellNavActive(contacts, "/orgs/org_1/agents", "org_1")).toBe(false);
        const order = SHELL_NAV.map((item) => item.id);
        expect(order.indexOf("contacts")).toBe(order.indexOf("channels") + 1);
    });

    it("keeps the legacy structure routes active on the departments item", () => {
        expect(DEPARTMENTS).toBeDefined();
        if (DEPARTMENTS === undefined) return;
        expect(isShellNavActive(DEPARTMENTS, "/orgs/org_1/structure", "org_1")).toBe(true);
        expect(isShellNavActive(DEPARTMENTS, "/orgs/org_1/equipe", "org_1")).toBe(true);
        expect(isShellNavActive(DEPARTMENTS, "/orgs/org_1/departamentos", "org_1")).toBe(true);
        expect(isShellNavActive(DEPARTMENTS, "/orgs/org_1/agents", "org_1")).toBe(false);
    });

    it("points diagnostics to the new route and keeps the legacy one active", () => {
        expect(shellRoute("diagnostics", "org_1")).toBe("/orgs/org_1/diagnostico");
        expect(DIAGNOSTICS).toBeDefined();
        if (DIAGNOSTICS === undefined) return;
        expect(isShellNavActive(DIAGNOSTICS, "/orgs/org_1/diagnostico", "org_1")).toBe(true);
        expect(isShellNavActive(DIAGNOSTICS, "/orgs/org_1/operacao", "org_1")).toBe(true);
        expect(isShellNavActive(DIAGNOSTICS, "/orgs/org_1/agents", "org_1")).toBe(false);
    });

    it("builds a rail item only for a ready configured module", () => {
        const modules: UiModuleConfig[] = [
            {
                id: "sample-mod",
                route: "samples",
                label: { "en-US": "Samples", "pt-BR": "Amostras" },
                icon: "calendar",
                assets: "/_sample-mod/",
                api: "/v1/sample-mod/",
                credential: "session",
            },
            {
                id: "probing-mod",
                route: "probing",
                label: { "en-US": "Probing" },
                icon: "grid",
                assets: "/_probing-mod/",
                api: "/v1/probing-mod/",
                credential: "session",
            },
            {
                id: "down-mod",
                route: "down",
                label: { "en-US": "Down" },
                icon: "grid",
                assets: "/_down-mod/",
                api: "/v1/down-mod/",
                credential: "session",
            },
        ];
        const discoveries = {
            "sample-mod": { status: "ready" },
            "probing-mod": { status: "probing" },
            "down-mod": { status: "unavailable" },
        };

        const items = moduleNavItems(modules, discoveries, "en-US");

        expect(items).toHaveLength(1);
        expect(items[0]?.id).toBe("module:sample-mod");
        expect(items[0]?.label).toBe("Samples");
        expect(items[0]?.icon).toBe(IconCalendar);
        expect(items[0]?.section).toBe(1);
        expect(items[0]?.route("org_1")).toBe("/orgs/org_1/samples");
        expect(moduleNavItems(modules, discoveries, "pt-BR")[0]?.label).toBe("Amostras");
        expect(moduleNavItems([], discoveries, "en-US")).toEqual([]);
        expect(moduleNavItems(modules, {}, "en-US")).toEqual([]);
    });

    it("places a management module in the management section and keeps the default placement otherwise", () => {
        const base = {
            route: "samples",
            label: { "en-US": "Samples" },
            icon: "grid",
            assets: "/_sample-mod/",
            api: "/v1/sample-mod/",
            credential: "session" as const,
        };
        const discoveries = {
            "sample-mod": { status: "ready" },
            "managed-mod": { status: "ready" },
        };

        const plain = moduleNavItems(
            [{ ...base, id: "sample-mod" }],
            discoveries,
            "en-US",
        );
        expect(plain[0]?.section).toBe(1);

        const managed = moduleNavItems(
            [
                {
                    ...base,
                    id: "managed-mod",
                    route: "managed",
                    assets: "/_managed-mod/",
                    api: "/v1/managed-mod/",
                    section: "management" as const,
                },
            ],
            discoveries,
            "en-US",
        );
        expect(managed[0]?.id).toBe("module:managed-mod");
        expect(managed[0]?.section).toBe(3);
        expect(managed[0]?.route("org_1")).toBe("/orgs/org_1/managed");
    });

    it("falls back to the en-US label and the grid icon for a ready module", () => {
        const modules: UiModuleConfig[] = [
            {
                id: "sample-mod",
                route: "samples",
                label: { "en-US": "Samples" },
                icon: "unknown-icon",
                assets: "/_sample-mod/",
                api: "/v1/sample-mod/",
                credential: "session",
            },
        ];

        const items = moduleNavItems(modules, { "sample-mod": { status: "ready" } }, "pt-BR");

        expect(items[0]?.label).toBe("Samples");
        expect(items[0]?.icon).toBe(IconGrid);
    });

    it("keeps a ready module item active on its route and below it", () => {
        const item = moduleNavItems(
            [
                {
                    id: "sample-mod",
                    route: "samples",
                    label: { "en-US": "Samples" },
                    icon: "grid",
                    assets: "/_sample-mod/",
                    api: "/v1/sample-mod/",
                    credential: "session",
                },
            ],
            { "sample-mod": { status: "ready" } },
            "en-US",
        )[0];
        expect(item).toBeDefined();
        if (item === undefined) return;
        expect(isShellNavActive(item, "/orgs/org_1/samples", "org_1")).toBe(true);
        expect(isShellNavActive(item, "/orgs/org_1/samples/deep/item", "org_1")).toBe(true);
        expect(isShellNavActive(item, "/orgs/org_1/samplesx", "org_1")).toBe(false);
        expect(isShellNavActive(item, "/orgs/org_1/agents", "org_1")).toBe(false);
    });

    it("keeps the opt-in POP Flow item out of the static rail and active on its routes", () => {
        expect(shellRoute("flows", "org_1")).toBe("/orgs/org_1/flows");
        expect(SHELL_NAV.some((item) => item.id === "flows")).toBe(false);
        expect(POP_FLOW_NAV_ITEM.id).toBe("flows");
        expect(POP_FLOW_NAV_ITEM.route("org_1")).toBe("/orgs/org_1/flows");
        expect(isShellNavActive(POP_FLOW_NAV_ITEM, "/orgs/org_1/flows", "org_1")).toBe(true);
        expect(
            isShellNavActive(POP_FLOW_NAV_ITEM, "/orgs/org_1/flows/draft_1", "org_1"),
        ).toBe(true);
        expect(isShellNavActive(POP_FLOW_NAV_ITEM, "/orgs/org_1/agents", "org_1")).toBe(false);
    });

    it("keeps the default POP Flow item when no override is configured", () => {
        const item = popFlowNavItem({}, "en-US");
        expect(item).toEqual(POP_FLOW_NAV_ITEM);
        expect(item.id).toBe("flows");
        expect(item.labelKey).toBe("navigation.popFlow");
        expect(item.label).toBeUndefined();
        expect(item.section).toBe(1);
        expect(item.route("org_1")).toBe("/orgs/org_1/flows");
        expect(popFlowNavItem({ pop_flow_label: {} }, "pt-BR")).toEqual(POP_FLOW_NAV_ITEM);
    });

    it("places the POP Flow item in the management section with the management override", () => {
        const item = popFlowNavItem({ pop_flow_section: "management" }, "en-US");
        const managedModule = moduleNavItems(
            [
                {
                    id: "managed-mod",
                    route: "managed",
                    label: { "en-US": "Managed" },
                    icon: "grid",
                    assets: "/_managed-mod/",
                    api: "/v1/managed-mod/",
                    credential: "session",
                    section: "management",
                },
            ],
            { "managed-mod": { status: "ready" } },
            "en-US",
        )[0];
        expect(item.section).toBe(3);
        expect(item.section).toBe(managedModule?.section);
        expect(item.labelKey).toBe("navigation.popFlow");
        expect(isShellNavActive(item, "/orgs/org_1/flows", "org_1")).toBe(true);
        expect(isShellNavActive(item, "/orgs/org_1/flows/draft_1", "org_1")).toBe(true);
    });

    it("uses the label override for the active locale with an en-US fallback", () => {
        const config = {
            pop_flow_label: { "en-US": "Example Flows", "pt-BR": "Exemplo" },
        };
        expect(popFlowNavItem(config, "pt-BR").label).toBe("Exemplo");
        expect(popFlowNavItem(config, "en-US").label).toBe("Example Flows");
        expect(popFlowNavItem(config, "fr-FR").label).toBe("Example Flows");
        expect(popFlowNavItem(config, "fr-FR").labelKey).toBeUndefined();
        expect(popFlowNavItem(config, "en-US").route("org_1")).toBe("/orgs/org_1/flows");
        expect(popFlowNavItem(config, "en-US").icon).toBe(POP_FLOW_NAV_ITEM.icon);
    });

    it("falls back to the i18n default label when the override has no matching locale", () => {
        const item = popFlowNavItem(
            { pop_flow_label: { "pt-BR": "Exemplo" } },
            "en-US",
        );
        expect(item.label).toBeUndefined();
        expect(item.labelKey).toBe("navigation.popFlow");
        expect(item.section).toBe(1);

        const managed = popFlowNavItem(
            {
                pop_flow_label: { "pt-BR": "Exemplo" },
                pop_flow_section: "management",
            },
            "en-US",
        );
        expect(managed.label).toBeUndefined();
        expect(managed.labelKey).toBe("navigation.popFlow");
        expect(managed.section).toBe(3);
    });
});

describe("shell navigation access", () => {
    it("shows the users item only with an admin in the account mode", () => {
        const ids = (items: { id: string }[]) => items.map((item) => item.id);

        expect(ids(allowedShellNav(SHELL_NAV, true, true))).toContain("users");
        expect(ids(allowedShellNav(SHELL_NAV, true, false))).not.toContain("users");
        expect(ids(allowedShellNav(SHELL_NAV, false, true))).not.toContain("users");
        expect(ids(allowedShellNav(SHELL_NAV, false, false))).not.toContain("users");
    });

    it("keeps the hidden departments item through the access filter", () => {
        expect(allowedShellNav(SHELL_NAV, false, false).map((item) => item.id)).toContain(
            "departments",
        );
        expect(visibleShellNav(SHELL_NAV).map((item) => item.id)).not.toContain("departments");
    });

    it("filters the admin-only advanced item", () => {
        const all = [...SHELL_NAV, ...SHELL_NAV_ADVANCED];

        expect(allowedShellNav(all, false, true).map((item) => item.id)).not.toContain(
            "diagnostics",
        );
        expect(allowedShellNav(all, true, true).map((item) => item.id)).toContain("diagnostics");
    });
});

describe("shell navigation panel groups", () => {
    it("keeps the panel order and the management group", () => {
        expect(SHELL_NAV.map((item) => item.id)).toEqual([
            "home",
            "inbox",
            "internal",
            "assistants",
            "knowledge",
            "channels",
            "contacts",
            "catalog",
            "departments",
            "users",
            "company",
            "assistant",
        ]);
        expect(SHELL_NAV.filter((item) => item.section === 3).map((item) => item.id)).toEqual([
            "catalog",
            "departments",
            "users",
            "company",
        ]);
        expect(SHELL_NAV.some((item) => item.id === "help")).toBe(false);
        expect(SHELL_NAV[SHELL_NAV.length - 1]?.toggle).toBe("assistant");
    });

    it("maps every visible page item to its menu seal", () => {
        expect(
            visibleShellNav(SHELL_NAV)
                .filter((item) => item.toggle === undefined)
                .map((item) => item.seal),
        ).toEqual([
            "inicio",
            "conversas",
            "internas",
            "agentes",
            "conhecimento",
            "canais",
            "contatos",
            "catalogo",
            "membros",
            "empresa",
        ]);
        expect(SHELL_NAV_ADVANCED[0]?.seal).toBe("diagnostico");
        expect(SHELL_NAV.find((item) => item.id === "assistant")?.seal).toBeUndefined();
    });
});

describe("shell navigation departments", () => {
    const items = departmentNavItems([
        { id: "dep_reception", name: "Reception", open: 3 },
        { id: "dep_sales", name: "Sales", open: 0 },
    ]);

    it("builds an item for every department, including one with no conversations", () => {
        expect(DEPARTMENT_NAV_LIMIT).toBe(3);
        expect(items).toHaveLength(2);
        expect(items[0]?.id).toBe("department:dep_reception");
        expect(items[0]?.label).toBe("Reception");
        expect(items[0]?.seal).toBe("R");
        expect(items[0]?.section).toBe(2);
        expect(items[0]?.route("org_1")).toBe(
            "/orgs/org_1/inbox?department=dep_reception",
        );
        expect(items[0]?.departmentSignals).toEqual({
            open: 3,
            unread: 0,
            waiting: 0,
            activity: false,
        });
        expect(items[1]?.id).toBe("department:dep_sales");
        expect(items[1]?.label).toBe("Sales");
        expect(items[1]?.seal).toBe("S");
        expect(items[1]?.section).toBe(2);
        expect(items[1]?.route("org_1")).toBe(
            "/orgs/org_1/inbox?department=dep_sales",
        );
        expect(items[1]?.departmentSignals).toEqual({
            open: 0,
            unread: 0,
            waiting: 0,
            activity: false,
        });
    });

    it("cuts the department group at three items in the given order", () => {
        const limited = departmentNavItems([
            { id: "dep_alpha", name: "Alpha", open: 0 },
            { id: "dep_bravo", name: "Bravo", open: 0 },
            { id: "dep_charlie", name: "Charlie", open: 0 },
            { id: "dep_delta", name: "Delta", open: 0 },
        ]);

        expect(limited).toHaveLength(3);
        expect(limited.map((item) => item.id)).toEqual([
            "department:dep_alpha",
            "department:dep_bravo",
            "department:dep_charlie",
        ]);
    });

    it("marks only the selected department as active and clears the conversations item", () => {
        const department = items[0];
        if (department === undefined) return;
        expect(isShellNavActive(department, "/orgs/org_1/inbox", "org_1", "")).toBe(false);
        expect(
            isShellNavActive(
                department,
                "/orgs/org_1/inbox",
                "org_1",
                "?department=dep_reception",
            ),
        ).toBe(true);
        expect(
            isShellNavActive(
                department,
                "/orgs/org_1/inbox",
                "org_1",
                "?department=dep_sales",
            ),
        ).toBe(false);
        expect(INBOX).toBeDefined();
        if (INBOX === undefined) return;
        expect(
            isShellNavActive(INBOX, "/orgs/org_1/inbox", "org_1", "?department=dep_reception"),
        ).toBe(false);
    });
});
