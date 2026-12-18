import { afterEach, describe, expect, it, vi } from "vitest";
import { FakeServer } from "../testing/server";
import {
    createOrgIntegration,
    deleteOrgIntegration,
    disconnectOrgWhatsapp,
    generateOrgWhatsappQr,
    getOrgIntegration,
    listOrgIntegrations,
    readOrgWhatsappState,
    updateOrgIntegration,
    type Integration,
} from "./integrations";

const ORG = "org_1";

function integration(overrides: Partial<Integration> = {}): Integration {
    return {
        id: "int_1",
        agent_id: null,
        kind: "whatsapp",
        status: "active",
        connection_state: "disconnected",
        version: 1,
        has_secret: false,
        configuration: {},
        ...overrides,
    };
}

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("org-level integration API", () => {
    it("lists organization integrations from the org route", async () => {
        const items = [integration(), integration({ id: "int_2", agent_id: "agent_1" })];
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/integrations?limit=200`, {
                status: 200,
                body: { items, next_cursor: null },
            })
            .install();

        const result = await listOrgIntegrations(ORG);

        expect(result).toEqual(items);
        expect(result[0]?.agent_id).toBeNull();
        expect(result[1]?.agent_id).toBe("agent_1");
        expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/integrations`)).toHaveLength(1);
    });

    it("lists organization integrations filtered by member owner", async () => {
        const items = [
            integration({
                id: "int_member",
                owner_kind: "member",
                owner_actor_id: "user:alice",
                agent_id: null,
            }),
        ];
        const server = new FakeServer()
            .respond(
                "GET",
                `/admin/v1/orgs/${ORG}/integrations?limit=200&owner_actor_id=user%3Aalice`,
                { status: 200, body: { items, next_cursor: null } },
            )
            .install();

        const result = await listOrgIntegrations(ORG, { owner: "user:alice" });

        expect(result).toEqual(items);
        expect(result[0]?.owner_kind).toBe("member");
        expect(result[0]?.owner_actor_id).toBe("user:alice");
        expect(
            server.callsFor("GET", `/admin/v1/orgs/${ORG}/integrations`),
        ).toHaveLength(1);
    });

    it("creates an integration with a member owner and sends the filter query", async () => {
        const created = integration({
            id: "int_member",
            owner_kind: "member",
            owner_actor_id: "user:alice",
            agent_id: null,
        });
        const server = new FakeServer()
            .respond("POST", `/admin/v1/orgs/${ORG}/integrations`, {
                status: 201,
                body: created,
            })
            .install();

        const result = await createOrgIntegration(ORG, {
            kind: "whatsapp",
            status: "active",
            owner_actor_id: "user:alice",
        });

        expect(result).toEqual(created);
        expect(
            server.callsFor("POST", `/admin/v1/orgs/${ORG}/integrations`)[0]?.body,
        ).toEqual({
            kind: "whatsapp",
            status: "active",
            owner_actor_id: "user:alice",
        });

        const listServer = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/integrations?limit=200`, {
                status: 200,
                body: { items: [created], next_cursor: null },
            })
            .install();
        const members = await listOrgIntegrations(ORG);
        expect(members).toEqual([created]);
        expect(
            listServer.callsFor("GET", `/admin/v1/orgs/${ORG}/integrations`),
        ).toHaveLength(1);
    });

    it("creates an assistant-less integration on the org route", async () => {
        const created = integration({ id: "int_less" });
        const server = new FakeServer()
            .respond("POST", `/admin/v1/orgs/${ORG}/integrations`, {
                status: 201,
                body: created,
            })
            .install();

        const result = await createOrgIntegration(ORG, {
            kind: "whatsapp",
            status: "active",
            agent_id: null,
            configuration: { phone: "5521973900086", department_id: "dep_1" },
        });

        expect(result).toEqual(created);
        const call = server.callsFor("POST", `/admin/v1/orgs/${ORG}/integrations`)[0];
        expect(call?.body).toEqual({
            kind: "whatsapp",
            status: "active",
            agent_id: null,
            config_json: { phone: "5521973900086", department_id: "dep_1" },
        });
    });

    it("creates an integration bound to an assistant on the org route", async () => {
        const created = integration({ id: "int_assisted", agent_id: "agent_1" });
        const server = new FakeServer()
            .respond("POST", `/admin/v1/orgs/${ORG}/integrations`, {
                status: 201,
                body: created,
            })
            .install();

        await createOrgIntegration(ORG, {
            kind: "whatsapp",
            agent_id: "agent_1",
            configuration: { phone: "5521973900086" },
        });

        expect(
            server.callsFor("POST", `/admin/v1/orgs/${ORG}/integrations`)[0]?.body,
        ).toEqual({
            kind: "whatsapp",
            agent_id: "agent_1",
            config_json: { phone: "5521973900086" },
        });
    });

    it("reads, updates and deletes an organization integration", async () => {
        const current = integration({ id: "int_1", version: 4 });
        const updated = integration({ id: "int_1", version: 5, status: "inactive" });
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/integrations/int_1`, {
                status: 200,
                body: current,
            })
            .respond("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_1`, {
                status: 200,
                body: updated,
            })
            .respond("DELETE", `/admin/v1/orgs/${ORG}/integrations/int_1`, {
                status: 200,
                body: { deleted: true },
            })
            .install();

        expect(await getOrgIntegration(ORG, "int_1")).toEqual(current);
        expect(
            await updateOrgIntegration(ORG, "int_1", 4, {
                status: "inactive",
                configuration: { phone: "5521973900086" },
                secrets: { api_key: "secret" },
            }),
        ).toEqual(updated);
        await deleteOrgIntegration(ORG, "int_1");

        const patch = server.callsFor("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_1`)[0];
        expect(patch?.headers["if-match"]).toBe("4");
        expect(patch?.body).toEqual({
            status: "inactive",
            config_json: { phone: "5521973900086" },
            secrets: { api_key: "secret" },
        });
        expect(
            server.callsFor("DELETE", `/admin/v1/orgs/${ORG}/integrations/int_1`),
        ).toHaveLength(1);
    });

    it("drives WhatsApp QR, state and disconnect through the org routes", async () => {
        const server = new FakeServer()
            .respond("POST", `/admin/v1/orgs/${ORG}/integrations/int_1/whatsapp/qrcode`, {
                status: 200,
                body: {
                    qrcode: { base64: "qr" },
                    state: "close",
                    connection_state: "awaiting_scan",
                },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/integrations/int_1/whatsapp/state`, {
                status: 200,
                body: { state: "open", connection_state: "connected", phone: "5521973900086" },
            })
            .respond("POST", `/admin/v1/orgs/${ORG}/integrations/int_1/whatsapp/disconnect`, {
                status: 200,
                body: { connection_state: "disconnected", disconnected: true },
            })
            .install();

        const qr = await generateOrgWhatsappQr(ORG, "int_1", 2, "5521973900086");
        const state = await readOrgWhatsappState(ORG, "int_1");
        const disconnected = await disconnectOrgWhatsapp(ORG, "int_1", 2);

        expect(qr.connection_state).toBe("awaiting_scan");
        expect(state.connection_state).toBe("connected");
        expect(disconnected.disconnected).toBe(true);
        const qrCall = server.callsFor("POST", "/whatsapp/qrcode")[0];
        expect(qrCall?.headers["if-match"]).toBe("2");
        expect(qrCall?.body).toEqual({ number: "5521973900086" });
        expect(server.callsFor("GET", "/whatsapp/state")[0]?.url).toBe(
            `/admin/v1/orgs/${ORG}/integrations/int_1/whatsapp/state`,
        );
        const disconnectCall = server.callsFor("POST", "/whatsapp/disconnect")[0];
        expect(disconnectCall?.headers["if-match"]).toBe("2");
        expect(disconnectCall?.url).toBe(
            `/admin/v1/orgs/${ORG}/integrations/int_1/whatsapp/disconnect`,
        );
        expect(server.calls.filter((call) => call.url.includes("/agents/"))).toHaveLength(0);
    });
});
