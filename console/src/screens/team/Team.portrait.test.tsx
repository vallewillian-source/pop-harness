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
import { ConsoleModeProvider } from "../../components/shell/mode";
import { FakeServer } from "../../testing/server";
import { TeamScreen } from "./TeamScreen";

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
            kind: "token",
            role: "admin",
            level: "admin",
            user: null,
        },
        canWrite: true,
        canAdmin: true,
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
            description: "First contact and appointments",
            status: "active",
            version: 1,
            created_at: 1_700_000_000_000,
            updated_at: 1_700_000_000_000,
        },
        {
            id: "dep_portrait_2",
            org_id: ORG,
            name: "Billing",
            description: "Invoices and refunds",
            status: "active",
            version: 1,
            created_at: 1_700_000_000_000,
            updated_at: 1_700_000_000_000,
        },
    ],
    next_cursor: null,
};

const AGENTS = {
    items: [
        {
            id: "agent_portrait_1",
            org_id: ORG,
            name: "Beatriz",
            slug: "beatriz",
            description: "Clinic attendant",
            status: "active",
            default_department_id: "dep_portrait_1",
            human_handoff_department_id: "dep_portrait_1",
            version: 1,
            created_at: 1_700_000_000_000,
            updated_at: 1_700_000_000_000,
        },
        {
            id: "agent_portrait_2",
            org_id: ORG,
            name: "Caio",
            slug: "caio",
            description: "Billing attendant",
            status: "active",
            default_department_id: null,
            human_handoff_department_id: "dep_portrait_2",
            version: 1,
            created_at: 1_700_000_000_000,
            updated_at: 1_700_000_000_000,
        },
    ],
    next_cursor: null,
};

function mount(registry: AffordanceRegistry): void {
    render(
        <AffordanceProvider registry={registry} pause={new PauseController()}>
            <MemoryRouter initialEntries={[`/orgs/${ORG}/equipe`]}>
                <ConsoleModeProvider>
                    <Routes>
                        <Route path="/orgs/:orgId/equipe" element={<TeamScreen />} />
                    </Routes>
                </ConsoleModeProvider>
            </MemoryRouter>
        </AffordanceProvider>,
    );
}

async function teamPortrait() {
    new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
            status: 200,
            body: DEPARTMENTS,
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/agents`, { status: 200, body: AGENTS })
        .install();
    const registry = new AffordanceRegistry();
    mount(registry);
    await waitFor(() => {
        if (!registry.has("team.member")) throw new Error("team affordances are not registered yet");
        if ((registry.get("team.member")?.total ?? 0) === 0) throw new Error("agents are still loading");
    });
    const screen: SnapshotScreen = { route: "team", level: "write" };
    const { snapshot, tokens } = serializeFor(screen, registry);
    const sample = { screen, portrait: snapshot, tokens };
    cleanup();
    vi.unstubAllGlobals();
    return sample;
}

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("Team portrait", () => {
    it("stays inside the token budget and exposes the team affordances", async () => {
        const sample = await teamPortrait();
        expect(
            sample.tokens,
            `portrait of ${sample.screen.route} uses ${sample.tokens} estimated tokens (budget ${BUDGET}):\n${sample.portrait}`,
        ).toBeLessThanOrEqual(BUDGET);
        expect(sample.portrait).toContain("team.member");
        expect(sample.portrait).toContain("team.invite");
        expect(sample.portrait).toContain("team.remove");
        expect(sample.portrait).toContain("team.role");
    });
});
