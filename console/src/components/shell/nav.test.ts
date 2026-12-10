import { describe, expect, it } from "vitest";
import {
    departmentNavItems,
    isShellNavActive,
    POP_FLOW_NAV_ITEM,
    shellRoute,
    SHELL_NAV,
    SHELL_NAV_ADVANCED,
} from "./nav";

const TEAM = SHELL_NAV.find((item) => item.id === "team");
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

    it("points the team item to the new route", () => {
        expect(shellRoute("team", "org_1")).toBe("/orgs/org_1/equipe");
    });

    it("keeps the legacy structure route active", () => {
        expect(TEAM).toBeDefined();
        if (TEAM === undefined) return;
        expect(isShellNavActive(TEAM, "/orgs/org_1/structure", "org_1")).toBe(true);
        expect(isShellNavActive(TEAM, "/orgs/org_1/equipe", "org_1")).toBe(true);
        expect(isShellNavActive(TEAM, "/orgs/org_1/agents", "org_1")).toBe(false);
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
            "team",
            "company",
            "help",
            "assistant",
        ]);
        expect(SHELL_NAV.filter((item) => item.section === 3).map((item) => item.id)).toEqual([
            "catalog",
            "team",
            "company",
            "help",
        ]);
        expect(SHELL_NAV[SHELL_NAV.length - 1]?.toggle).toBe("assistant");
    });

    it("maps every page item to its menu seal", () => {
        expect(SHELL_NAV.filter((item) => item.toggle === undefined).map((item) => item.seal)).toEqual([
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
