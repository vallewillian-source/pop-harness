import { describe, expect, it } from "vitest";
import { IconUsers } from "@sofacoding/sofa-ui";
import {
    allowedShellNav,
    departmentNavItems,
    isShellNavActive,
    POP_FLOW_NAV_ITEM,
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
        expect(isShellNavActive(INBOX, "/orgs/org_1/agents", "org_1")).toBe(false);
    });

    it("gives the internal chats their own item, active on the internal routes", () => {
        const internal = SHELL_NAV.find((item) => item.id === "internal");
        expect(internal).toBeDefined();
        if (internal === undefined) return;
        expect(shellRoute("internal", "org_1")).toBe("/orgs/org_1/inbox/internal");
        expect(isShellNavActive(internal, "/orgs/org_1/inbox/internal", "org_1")).toBe(true);
        expect(isShellNavActive(internal, "/orgs/org_1/inbox/internal/conv_1", "org_1")).toBe(
            true,
        );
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
            "catalog",
            "departments",
            "users",
            "company",
            "help",
            "assistant",
        ]);
        expect(SHELL_NAV.filter((item) => item.section === 3).map((item) => item.id)).toEqual([
            "catalog",
            "departments",
            "users",
            "company",
            "help",
        ]);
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
            "catalogo",
            "membros",
            "empresa",
            "ajuda",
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

    it("keeps only the departments with open conversations in the department group", () => {
        expect(items).toHaveLength(1);
        expect(items[0]?.id).toBe("department:dep_reception");
        expect(items[0]?.label).toBe("Reception");
        expect(items[0]?.seal).toBe("R");
        expect(items[0]?.section).toBe(2);
        expect(items[0]?.route("org_1")).toBe(
            "/orgs/org_1/inbox?department=dep_reception",
        );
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
