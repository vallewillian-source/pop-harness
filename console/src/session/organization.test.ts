import { afterEach, describe, expect, it } from "vitest";
import type { Org } from "../api/client";
import type { HumanUser } from "./human";
import {
    ACTIVE_TENANT_KEY,
    ORG_NOTICE_KEY,
    activeLevel,
    activeRole,
    buildMemberships,
    clearActiveTenant,
    consumeOrgNotice,
    decodeTokenOrgId,
    orgHomePath,
    readActiveTenant,
    readOrgNotice,
    writeActiveTenant,
    writeOrgNotice,
} from "./organization";

const TENANT_A = "tenant_a";
const TENANT_B = "tenant_b";

const ORG_A: Org = {
    id: "org_1",
    name: "Alpha",
    slug: "alpha",
    status: "active",
    external_tenant_id: TENANT_A,
} as Org;
const ORG_B: Org = {
    id: "org_2",
    name: "Beta",
    slug: "beta",
    status: "active",
    external_tenant_id: TENANT_B,
} as Org;

function jwt(claims: Record<string, unknown>): string {
    const payload = window
        .btoa(JSON.stringify(claims))
        .replace(/\+/g, "-")
        .replace(/\//g, "_")
        .replace(/=+$/, "");
    return `eyJhbGciOiJFZERTQSIsImtpZCI6ImsxIn0.${payload}.c2ln`;
}

function user(organizations: HumanUser["organizations"]): HumanUser {
    return {
        id: "usr_1",
        email: "ana@example.com",
        display_name: "Ana",
        organizations,
    };
}

afterEach(() => {
    window.sessionStorage.clear();
});

describe("decodeTokenOrgId", () => {
    it("reads the org_id claim from a signed token", () => {
        expect(decodeTokenOrgId(jwt({ org_id: TENANT_A, sub: "usr_1" }))).toBe(TENANT_A);
    });

    it("returns null for opaque, malformed and org-less tokens", () => {
        expect(decodeTokenOrgId("poph_token")).toBeNull();
        expect(decodeTokenOrgId("human_access")).toBeNull();
        expect(decodeTokenOrgId("a.b")).toBeNull();
        expect(decodeTokenOrgId("a..c")).toBeNull();
        expect(decodeTokenOrgId(jwt({ sub: "usr_1" }))).toBeNull();
        expect(decodeTokenOrgId(jwt({ org_id: "" }))).toBeNull();
        expect(decodeTokenOrgId(jwt({ org_id: 7 }))).toBeNull();
        expect(decodeTokenOrgId(null)).toBeNull();
        expect(decodeTokenOrgId(undefined)).toBeNull();
        expect(decodeTokenOrgId("")).toBeNull();
    });
});

describe("tab organization storage", () => {
    it("round-trips the active tenant in sessionStorage and clears it", () => {
        expect(readActiveTenant()).toBeNull();
        writeActiveTenant(TENANT_A);
        expect(window.sessionStorage.getItem(ACTIVE_TENANT_KEY)).toBe(TENANT_A);
        expect(readActiveTenant()).toBe(TENANT_A);
        clearActiveTenant();
        expect(readActiveTenant()).toBeNull();
    });

    it("treats a blank stored tenant as unset", () => {
        window.sessionStorage.setItem(ACTIVE_TENANT_KEY, "  ");
        expect(readActiveTenant()).toBeNull();
    });
});

describe("one-shot org notice", () => {
    it("stores the reason and consumes it exactly once", () => {
        expect(readOrgNotice()).toBeNull();
        writeOrgNotice("access-ended");
        expect(window.sessionStorage.getItem(ORG_NOTICE_KEY)).toBe("access-ended");
        expect(consumeOrgNotice()).toBe("access-ended");
        expect(consumeOrgNotice()).toBeNull();
        expect(readOrgNotice()).toBeNull();
    });

    it("ignores an unknown stored reason", () => {
        window.sessionStorage.setItem(ORG_NOTICE_KEY, "something-else");
        expect(readOrgNotice()).toBeNull();
        expect(consumeOrgNotice()).toBeNull();
    });
});

describe("org home path", () => {
    it("builds the full-navigation home path", () => {
        expect(orgHomePath("org_2")).toBe("/orgs/org_2/inicio");
    });
});

describe("active organization role", () => {
    const both = user([
        { org_id: TENANT_A, name: "Alpha", roles: ["owner"] },
        { org_id: TENANT_B, name: "Beta", roles: ["viewer"] },
    ]);

    it("takes the role of the active organization only", () => {
        expect(activeRole(both, [ORG_A], TENANT_A)).toBe("owner");
        expect(activeRole(both, [ORG_B], TENANT_B)).toBe("viewer");
        expect(activeLevel(both, [ORG_B], TENANT_B)).toBe("read");
        expect(activeLevel(both, [ORG_A], TENANT_A)).toBe("admin");
    });

    it("matches a membership by harness id when there is no tenant bridge", () => {
        const plain: Org = {
            id: TENANT_A,
            name: "Alpha",
            slug: "alpha",
            status: "active",
            external_tenant_id: null,
        } as unknown as Org;
        expect(activeRole(both, [plain], TENANT_A)).toBe("owner");
    });

    it("falls back to the only membership when nothing matches the active org", () => {
        const single = user([{ org_id: TENANT_B, name: "Beta", roles: ["manager"] }]);
        expect(activeRole(single, [ORG_A], TENANT_A)).toBe("manager");
    });

    it("reads when several memberships exist and none matches the active org", () => {
        expect(activeRole(both, [], null)).toBeNull();
        expect(activeRole(both, [{ ...ORG_A, external_tenant_id: "tenant_x" }], "tenant_x")).toBeNull();
        expect(activeLevel(both, [], null)).toBe("read");
    });
});

describe("buildMemberships", () => {
    const both = user([
        { org_id: TENANT_A, name: "Alpha", roles: ["owner"] },
        { org_id: TENANT_B, name: "Beta", roles: ["viewer"] },
    ]);

    it("marks the membership of the token organization as current", () => {
        expect(buildMemberships(both, [ORG_B], TENANT_B)).toEqual([
            { tenantId: TENANT_A, name: "Alpha", current: false },
            { tenantId: TENANT_B, name: "Beta", current: true },
        ]);
    });

    it("marks current by harness id without a tenant bridge", () => {
        const plain: Org = {
            id: TENANT_A,
            name: "Alpha",
            slug: "alpha",
            status: "active",
            external_tenant_id: null,
        } as unknown as Org;
        expect(buildMemberships(both, [plain], TENANT_A)[0]?.current).toBe(true);
        expect(buildMemberships(both, [plain], TENANT_A)[1]?.current).toBe(false);
    });

    it("marks nothing current without a token organization", () => {
        expect(buildMemberships(both, [ORG_A], null).every((entry) => !entry.current)).toBe(true);
    });

    it("is empty when the user has no memberships", () => {
        expect(buildMemberships(user([]), [ORG_A], TENANT_A)).toEqual([]);
    });
});
