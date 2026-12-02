import { describe, expect, it } from "vitest";
import {
    isShellNavActive,
    shellRoute,
    SHELL_NAV,
} from "./nav";

const TEAM = SHELL_NAV.find((item) => item.id === "team");

describe("shell navigation", () => {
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
});
