import { describe, expect, it } from "vitest";
import {
    isShellNavActive,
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
        expect(isShellNavActive(INBOX, "/orgs/org_1/inbox/internal", "org_1")).toBe(true);
        expect(isShellNavActive(INBOX, "/orgs/org_1/agents", "org_1")).toBe(false);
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
});

describe("shell navigation panel groups", () => {
    it("keeps the panel order and the management group", () => {
        expect(SHELL_NAV.map((item) => item.id)).toEqual([
            "home",
            "inbox",
            "assistants",
            "knowledge",
            "channels",
            "catalog",
            "team",
            "company",
            "help",
            "assistant",
        ]);
        expect(SHELL_NAV.filter((item) => item.section === 2).map((item) => item.id)).toEqual([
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
