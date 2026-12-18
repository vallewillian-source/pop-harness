import { cleanup, render, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
    AffordanceProvider,
    AffordanceRegistry,
    PauseController,
    serializeFor,
} from "../../assistant";
import { invalidateHomeData } from "../../components/shell/homeData";
import { ConsoleModeProvider } from "../../components/shell/mode";
import { FakeServer } from "../../testing/server";
import { ChannelsScreen } from "./ChannelsScreen";

vi.mock("../../session/Session", () => ({
    useSession: () => ({ canWrite: true, canAdmin: true }),
}));

const ORG = "org_channels_portrait";
const AGENT = "agent_channels_portrait";
const PHONE = "+55 11 90000-0000";
const BUDGET = 800;

function channelsServer() {
    return new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/integrations`, {
            status: 200,
            body: {
                items: [
                    {
                        id: "int_whatsapp",
                        agent_id: AGENT,
                        kind: "whatsapp",
                        status: "active",
                        connection_state: "connected",
                        version: 1,
                        has_secret: true,
                        configuration: { phone: PHONE },
                    },
                    {
                        id: "int_site",
                        agent_id: AGENT,
                        kind: "webchat",
                        status: "active",
                        connection_state: "connected",
                        version: 1,
                        has_secret: false,
                        configuration: { public_url: "chat.example.test" },
                    },
                ],
                next_cursor: null,
            },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/agents/${AGENT}/test-chat`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
            status: 200,
            body: {
                items: [
                    {
                        id: AGENT,
                        org_id: ORG,
                        name: "Example assistant",
                        slug: "example-assistant",
                        description: "",
                        status: "active",
                        default_department_id: null,
                        human_handoff_department_id: null,
                        version: 1,
                        created_at: 1,
                        updated_at: 1,
                    },
                ],
                next_cursor: null,
            },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/knowledge`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/products`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/matrix/spaces`, {
            status: 200,
            body: { items: [] },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/matrix`, {
            status: 200,
            body: {
                enabled: false,
                connected: false,
                pending_failures: 0,
                updated_at: 1,
            },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
            status: 200,
            body: { items: [] },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}`, {
            status: 200,
            body: {
                id: ORG,
                name: "Example company",
                slug: "example-company",
                status: "active",
                version: 1,
                config: {},
                created_at: 1,
                updated_at: 1,
            },
        })
        .install();
}

function mount(registry: AffordanceRegistry) {
    render(
        <AffordanceProvider registry={registry} pause={new PauseController()}>
            <MemoryRouter initialEntries={[`/orgs/${ORG}/channels`]}>
                <ConsoleModeProvider>
                    <Routes>
                        <Route path="/orgs/:orgId/channels" element={<ChannelsScreen />} />
                    </Routes>
                </ConsoleModeProvider>
            </MemoryRouter>
        </AffordanceProvider>,
    );
}

describe("Channels portrait", () => {
    afterEach(() => {
        cleanup();
        vi.unstubAllGlobals();
        invalidateHomeData();
    });

    it("fits the token budget and exposes the channel affordances without customer data", async () => {
        channelsServer();
        const registry = new AffordanceRegistry();
        mount(registry);

        await waitFor(() => {
            if (!registry.has("channels.connect")) {
                throw new Error("channel affordances are not registered yet");
            }
            if ((registry.get("channels.status")?.total ?? 0) < 2) {
                throw new Error("channels are still loading");
            }
        });

        expect(registry.get("channels.connect")?.commit).toMatchObject({
            risk: "R3",
            destructive: true,
        });
        expect(registry.get("channels.disconnect")?.commit).toMatchObject({
            risk: "R3",
            destructive: true,
        });

        const { snapshot, tokens } = serializeFor(
            { route: "channels", level: "write" },
            registry,
        );

        expect(tokens, snapshot).toBeLessThanOrEqual(BUDGET);
        expect(tokens, snapshot).toBeLessThanOrEqual(2_000);
        expect(snapshot).toContain("channels.status");
        expect(snapshot).toContain("channels.site");
        expect(snapshot).not.toContain("90000");
        expect(snapshot).not.toMatch(/customer|conversation/i);
    });
});
