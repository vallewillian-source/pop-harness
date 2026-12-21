jest.mock("@console/platform", () =>
    jest.requireActual("../platform/testPlatform").createMockPlatformModule(),
);

import { ApiError } from "@console/api/client";
import { configurePlatform, platform } from "@console/platform";
import {
    ORG_PICKER_PATH,
    findOrgByTenant,
    loadOrgsWithToken,
    orgInboxPath,
    resolveOrgLanding,
} from "./orgs";

const defaults = platform();

const HARNESS_A = {
    id: "org_1",
    name: "Alpha",
    slug: "alpha",
    status: "active",
    external_tenant_id: "tenant_a",
    config: {},
    created_at: 1,
    updated_at: 1,
    version: 1,
};
const HARNESS_B = {
    id: "org_2",
    name: "Beta",
    slug: "beta",
    status: "active",
    external_tenant_id: "tenant_b",
    config: {},
    created_at: 2,
    updated_at: 2,
    version: 1,
};

afterEach(() => {
    configurePlatform(defaults);
});

describe("organization landing", () => {
    it("sends the user to the last remembered organization", () => {
        expect(resolveOrgLanding([HARNESS_A, HARNESS_B], "org_2")).toBe("/orgs/org_2/inbox");
    });

    it("matches the remembered tenant against the harness organization", () => {
        expect(resolveOrgLanding([HARNESS_A, HARNESS_B], "tenant_b")).toBe("/orgs/org_2/inbox");
    });

    it("opens the only organization when there is no remembered choice", () => {
        expect(resolveOrgLanding([HARNESS_A], null)).toBe("/orgs/org_1/inbox");
    });

    it("shows the picker when the remembered organization is gone or there are several", () => {
        expect(resolveOrgLanding([HARNESS_A, HARNESS_B], "org_missing")).toBe(ORG_PICKER_PATH);
        expect(resolveOrgLanding([HARNESS_A, HARNESS_B], null)).toBe(ORG_PICKER_PATH);
        expect(resolveOrgLanding([], null)).toBe(ORG_PICKER_PATH);
    });

    it("builds the inbox path and finds organizations by id or tenant", () => {
        expect(orgInboxPath("org/1")).toBe("/orgs/org%2F1/inbox");
        expect(findOrgByTenant([HARNESS_A, HARNESS_B], "tenant_b")).toBe(HARNESS_B);
        expect(findOrgByTenant([HARNESS_A, HARNESS_B], "org_1")).toBe(HARNESS_A);
        expect(findOrgByTenant([HARNESS_A], "missing")).toBeUndefined();
    });
});

describe("loadOrgsWithToken", () => {
    it("loads organizations with an explicit bearer token through the platform", async () => {
        const fetchMock = jest.fn(async () =>
            new Response(JSON.stringify({ items: [HARNESS_A, HARNESS_B], next_cursor: null }), {
                status: 200,
                headers: { "content-type": "application/json" },
            }),
        );
        configurePlatform({
            apiBase: "https://backend.example.com",
            fetch: fetchMock as unknown as typeof fetch,
        });

        const orgs = await loadOrgsWithToken("token_b");

        expect(orgs).toEqual([HARNESS_A, HARNESS_B]);
        expect(fetchMock).toHaveBeenCalledWith("https://backend.example.com/admin/v1/orgs?limit=200", {
            headers: { accept: "application/json", authorization: "Bearer token_b" },
        });
    });

    it("raises an api error with the server code and message", async () => {
        configurePlatform({
            fetch: jest.fn(async () =>
                new Response(JSON.stringify({ code: "forbidden", message: "not a member" }), {
                    status: 403,
                }),
            ) as unknown as typeof fetch,
        });
        await expect(loadOrgsWithToken("token_b")).rejects.toMatchObject({
            status: 403,
            code: "forbidden",
            message: "not a member",
        });
    });

    it("raises a network error when the transport fails", async () => {
        configurePlatform({
            fetch: jest.fn(async () => {
                throw new Error("offline");
            }) as unknown as typeof fetch,
        });
        await expect(loadOrgsWithToken("token_b")).rejects.toBeInstanceOf(ApiError);
        await expect(loadOrgsWithToken("token_b")).rejects.toMatchObject({ status: 0, code: "network" });
    });
});
