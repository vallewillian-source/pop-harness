import { describe, expect, it } from "vitest";
import {
    canAdmin,
    canWrite,
    highestRole,
    levelForRole,
    levelFromRoles,
    levelRank,
    roleLevel,
} from "./access";

describe("session access levels", () => {
    it("mirrors the Harness role levels", () => {
        expect(roleLevel("viewer")).toBe("read");
        expect(roleLevel("operator")).toBe("write");
        expect(roleLevel("manager")).toBe("write");
        expect(roleLevel("admin")).toBe("admin");
        expect(roleLevel("owner")).toBe("admin");
        expect(roleLevel("service")).toBe("write");
    });

    it("keeps the levels ordered from read to platform", () => {
        expect(levelRank("read")).toBeLessThan(levelRank("write"));
        expect(levelRank("write")).toBeLessThan(levelRank("admin"));
        expect(levelRank("admin")).toBeLessThan(levelRank("platform"));
    });

    it("takes the highest mapped role and ignores unknown ones", () => {
        expect(highestRole(["operator", "admin"])).toBe("admin");
        expect(highestRole(["viewer", "operator"])).toBe("operator");
        expect(highestRole(["unknown"])).toBeNull();
        expect(highestRole([])).toBeNull();
        expect(levelFromRoles(["viewer"])).toBe("read");
        expect(levelFromRoles(["manager", "viewer"])).toBe("write");
        expect(levelForRole(null)).toBe("read");
    });

    it("gates writes and administration by level", () => {
        expect(canWrite("read")).toBe(false);
        expect(canAdmin("read")).toBe(false);
        expect(canWrite("write")).toBe(true);
        expect(canAdmin("write")).toBe(false);
        expect(canAdmin("admin")).toBe(true);
        expect(canAdmin("platform")).toBe(true);
    });
});
