import { describe, expect, it } from "vitest";
import type { Agent } from "../../api/agents";
import type { Integration } from "../../api/integrations";
import type { TestConversation } from "../../api/testChat";
import { assistantHealth } from "./assistantHealth";

const NOW = 1_700_000_000_000;

function agent(overrides: Partial<Agent> = {}): Agent {
    return {
        id: "ag_1",
        org_id: "org_1",
        name: "Bia",
        slug: "bia",
        description: "",
        status: "active",
        default_department_id: null,
        human_handoff_department_id: null,
        version: 1,
        created_at: NOW,
        updated_at: NOW,
        ...overrides,
    };
}

function integration(overrides: Partial<Integration> = {}): Integration {
    return {
        id: "int_1",
        agent_id: "ag_1",
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        has_secret: false,
        configuration: null,
        ...overrides,
    };
}

function test(overrides: Partial<TestConversation> = {}): TestConversation {
    return {
        id: "tc_1",
        org_id: "org_1",
        agent_id: "ag_1",
        channel: "test",
        status: "open",
        summary: null,
        version: 1,
        message_count: 1,
        created_at: NOW,
        updated_at: NOW,
        last_message_at: NOW,
        ...overrides,
    };
}

describe("assistantHealth", () => {
    it("marks an archived assistant as archived even when it has a connected channel", () => {
        const health = assistantHealth(
            agent({ status: "archived" }),
            [integration()],
            undefined,
        );

        expect(health.kind).toBe("archived");
        expect(health.tone).toBe("muted");
        expect(health.rank).toBe(6);
        expect(health.fix).toBeNull();
        expect(health.channels).toEqual([{ kind: "whatsapp", connected: true }]);
    });

    it("maps every non-active, non-archived status to paused", () => {
        for (const status of ["inactive", "draft", "paused"]) {
            const health = assistantHealth(agent({ status }), [], undefined);

            expect(health.kind).toBe("paused");
            expect(health.tone).toBe("muted");
            expect(health.rank).toBe(5);
            expect(health.fix).toBeNull();
        }
    });

    it("marks an active assistant with only disconnected channels as disconnected", () => {
        const health = assistantHealth(
            agent(),
            [
                integration({ kind: "whatsapp", connection_state: "disconnected" }),
                integration({ id: "int_2", kind: "site", connection_state: "awaiting_scan" }),
            ],
            undefined,
        );

        expect(health.kind).toBe("disconnected");
        expect(health.tone).toBe("danger");
        expect(health.rank).toBe(0);
        expect(health.fix).toEqual({ kind: "reconnect", channel: "whatsapp" });
        expect(health.channels).toEqual([
            { kind: "whatsapp", connected: false },
            { kind: "site", connected: false },
        ]);
    });

    it("marks an active assistant with no channels as no-channel", () => {
        const health = assistantHealth(agent(), [], undefined);

        expect(health.kind).toBe("no-channel");
        expect(health.tone).toBe("warning");
        expect(health.rank).toBe(2);
        expect(health.fix).toEqual({ kind: "connect", channel: null });
        expect(health.channels).toEqual([]);
    });

    it("ignores inactive integrations and unknown kinds", () => {
        const health = assistantHealth(
            agent(),
            [
                integration({ status: "inactive" }),
                integration({ id: "int_2", kind: "email", status: "active" }),
            ],
            undefined,
        );

        expect(health.kind).toBe("no-channel");
        expect(health.channels).toEqual([]);
    });

    it("is live with a reconnect fix when some channels are connected", () => {
        const health = assistantHealth(
            agent(),
            [
                integration({ kind: "whatsapp" }),
                integration({ id: "int_2", kind: "site", connection_state: "disconnected" }),
            ],
            undefined,
        );

        expect(health.kind).toBe("live");
        expect(health.tone).toBe("success");
        expect(health.rank).toBe(1);
        expect(health.fix).toEqual({ kind: "reconnect", channel: "site" });
    });

    it("ranks a live assistant that was never tested after one that was tested", () => {
        const neverTested = assistantHealth(agent(), [integration()], undefined);
        const tested = assistantHealth(agent(), [integration()], [test()]);

        expect(neverTested.kind).toBe("live");
        expect(neverTested.rank).toBe(3);
        expect(neverTested.fix).toBeNull();
        expect(neverTested.lastTestAt).toBeNull();
        expect(tested.kind).toBe("live");
        expect(tested.rank).toBe(4);
        expect(tested.lastTestAt).toBe(NOW);
    });

    it("uses the newest conversation, preferring last_message_at over updated_at", () => {
        const health = assistantHealth(
            agent(),
            [integration()],
            [
                test({ id: "tc_old", last_message_at: NOW - 60_000 }),
                test({ id: "tc_new", last_message_at: null, updated_at: NOW - 10_000 }),
                test({ id: "tc_middle", last_message_at: NOW - 30_000 }),
            ],
        );

        expect(health.lastTestAt).toBe(NOW - 10_000);
    });

    it("collapses several numbers of the same assistant into one WhatsApp channel", () => {
        const health = assistantHealth(
            agent(),
            [
                integration({ id: "int_a", kind: "whatsapp", configuration: { phone: "5521973900086" } }),
                integration({ id: "int_b", kind: "whatsapp", configuration: { phone: "+5511999999999" } }),
            ],
            undefined,
        );

        expect(health.channels).toEqual([{ kind: "whatsapp", connected: true }]);
        expect(health.kind).toBe("live");
    });

    it("collapses integrations by channel kind in whatsapp, site, element order", () => {
        const health = assistantHealth(
            agent(),
            [
                integration({ id: "int_element", kind: "element" }),
                integration({ id: "int_site", kind: "site" }),
                integration({ id: "int_wa_off", connection_state: "disconnected" }),
                integration({ id: "int_wa_on", kind: "whatsapp" }),
                integration({ id: "int_web", kind: "website", connection_state: "disconnected" }),
            ],
            undefined,
        );

        expect(health.channels).toEqual([
            { kind: "whatsapp", connected: true },
            { kind: "site", connected: true },
            { kind: "element", connected: true },
        ]);
        expect(health.kind).toBe("live");
        expect(health.fix).toBeNull();
    });
});
