import { describe, expect, it } from "vitest";
import { createToken, listTokens, tokensPath } from "./tokens";
import { FakeServer } from "../testing/server";

const ORG = "org_1";

describe("tokens client", () => {
    it("builds the list path with and without the audience filter", () => {
        expect(tokensPath(ORG)).toBe(`/admin/v1/orgs/${ORG}/tokens?limit=200`);
        expect(tokensPath(ORG, "mcp")).toBe(
            `/admin/v1/orgs/${ORG}/tokens?limit=200&audience=mcp`,
        );
    });

    it("lists MCP keys filtered by audience", async () => {
        const items = [
            {
                id: "tok_1",
                org_id: ORG,
                label: "Claude",
                status: "active",
                created_at: 1,
                revoked_at: null,
                access_level: "read",
                audience: "mcp",
            },
        ];
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/tokens`, {
                status: 200,
                body: { items, next_cursor: null },
            })
            .install();
        expect(await listTokens(ORG, "mcp")).toEqual(items);
        expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/tokens`)[0]?.url).toContain(
            "audience=mcp",
        );
    });

    it("creates an MCP key with level and audience", async () => {
        const created = {
            token: {
                id: "tok_1",
                org_id: ORG,
                label: "Claude",
                status: "active",
                created_at: 1,
                revoked_at: null,
                access_level: "write",
                audience: "mcp",
            },
            value: "poph_tok_1_secret",
        };
        const server = new FakeServer()
            .respond("POST", `/admin/v1/orgs/${ORG}/tokens`, { status: 201, body: created })
            .install();
        expect(await createToken(ORG, "Claude", { accessLevel: "write", audience: "mcp" })).toEqual(
            created,
        );
        expect(server.callsFor("POST", `/admin/v1/orgs/${ORG}/tokens`)[0]?.body).toEqual({
            label: "Claude",
            access_level: "write",
            audience: "mcp",
        });
    });

    it("keeps creating an api key with only the label when no options are passed", async () => {
        const created = {
            token: {
                id: "tok_2",
                org_id: null,
                label: "Global",
                status: "active",
                created_at: 1,
                revoked_at: null,
                access_level: null,
                audience: "api",
            },
            value: "pophg_tok_2_secret",
        };
        const server = new FakeServer()
            .respond("POST", `/admin/v1/orgs/${ORG}/tokens`, { status: 201, body: created })
            .install();
        await createToken(ORG, "Global");
        expect(server.callsFor("POST", `/admin/v1/orgs/${ORG}/tokens`)[0]?.body).toEqual({
            label: "Global",
        });
    });
});
