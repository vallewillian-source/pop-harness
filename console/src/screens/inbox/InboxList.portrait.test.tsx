import { cleanup, render, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
    AffordanceProvider,
    AffordanceRegistry,
    PauseController,
    serializeFor,
    type SnapshotScreen,
} from "../../assistant";
import { FakeServer } from "../../testing/server";
import { InboxList } from "./InboxList";

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: {
            token: "poph_portrait",
            scope: "org",
            orgs: [
                {
                    id: "org_portrait",
                    name: "Example Dentistry",
                    slug: "example-dentistry",
                    status: "active",
                },
            ],
            kind: "human",
            role: "operator",
            level: "write",
            user: {
                id: "actor_portrait",
                email: "operator@example.com",
                display_name: "Marina Souza",
                organizations: [],
            },
        },
        canWrite: true,
        canAdmin: false,
    }),
}));

const ORG = "org_portrait";
const BUDGET = 800;

const DEPARTMENTS = {
    items: [
        {
            id: "dep_portrait_1",
            org_id: ORG,
            name: "Reception",
            description: "",
            status: "active",
            version: 1,
            created_at: 1,
            updated_at: 1,
        },
        {
            id: "dep_portrait_2",
            org_id: ORG,
            name: "Billing",
            description: "",
            status: "active",
            version: 1,
            created_at: 1,
            updated_at: 1,
        },
    ],
    next_cursor: null,
};

function conversation(id: string, clientName: string, summary: string) {
    return {
        id,
        org_id: ORG,
        agent_id: "agent_portrait_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        client_name: clientName,
        agent_name: "Beatriz",
        summary,
        target_department_id: "dep_portrait_1",
        assignee_id: null,
        version: 1,
        created_at: 1,
        updated_at: Date.now() - 60_000,
        last_message_at: Date.now() - 60_000,
        unread: 2,
    };
}

const CONVERSATIONS = {
    items: [
        conversation("conv_portrait_1", "Ana Paula", "Can you confirm for Friday?"),
        conversation("conv_portrait_2", "Carlos Menezes", "I need to change my appointment."),
        conversation("conv_portrait_3", "Juliana Prado", "What is the price of the cleaning?"),
    ],
    next_cursor: null,
};

function openStream(): ReadableStream<Uint8Array> {
    return new ReadableStream({ start() {} });
}

function mount(registry: AffordanceRegistry): void {
    render(
        <AffordanceProvider registry={registry} pause={new PauseController()}>
            <MemoryRouter initialEntries={[`/orgs/${ORG}/inbox`]}>
                <Routes>
                    <Route path="/orgs/:orgId/inbox" element={<InboxList />} />
                </Routes>
            </MemoryRouter>
        </AffordanceProvider>,
    );
}

async function inboxPortrait() {
    new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations`, {
            status: 200,
            body: CONVERSATIONS,
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
            status: 200,
            body: DEPARTMENTS,
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/events`, {
            status: 200,
            stream: openStream(),
        })
        .install();
    const registry = new AffordanceRegistry();
    mount(registry);
    await waitFor(() => {
        if (!registry.has("inbox.conversation")) {
            throw new Error("inbox affordances are not registered yet");
        }
        if ((registry.get("inbox.conversation")?.total ?? 0) === 0) {
            throw new Error("conversations are still loading");
        }
    });
    const screen: SnapshotScreen = { route: "inbox.list", level: "write" };
    const { snapshot, tokens } = serializeFor(screen, registry);
    const sample = { screen, portrait: snapshot, tokens };
    cleanup();
    vi.unstubAllGlobals();
    return sample;
}

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("Inbox list portrait", () => {
    it("stays inside the token budget and carries only counts and filters", async () => {
        const sample = await inboxPortrait();
        expect(
            sample.tokens,
            `portrait of ${sample.screen.route} uses ${sample.tokens} estimated tokens (budget ${BUDGET}):\n${sample.portrait}`,
        ).toBeLessThanOrEqual(BUDGET);
        expect(sample.portrait).toContain("inbox.search");
        expect(sample.portrait).toContain("inbox.filter");
        expect(sample.portrait).toContain("inbox.conversation");
        for (const customer of ["Ana Paula", "Carlos Menezes", "Juliana Prado"]) {
            expect(sample.portrait).not.toContain(customer);
        }
        expect(sample.portrait).not.toContain("Can you confirm for Friday?");
        expect(sample.portrait).not.toContain("5511999990000");
    });
});
