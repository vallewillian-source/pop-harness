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
import { CompanyScreen } from "./CompanyScreen";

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
        reloadOrgs: async () => undefined,
    }),
}));

const ORG = "org_portrait";
const BUDGET = 800;

const COMPANY = {
    id: ORG,
    name: "Example Dentistry",
    slug: "example-dentistry",
    status: "active",
    version: 3,
    config: { description: "Dental clinic in Sao Paulo", retention_days: 30 },
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
};

function mount(registry: AffordanceRegistry): void {
    render(
        <AffordanceProvider registry={registry} pause={new PauseController()}>
            <MemoryRouter initialEntries={[`/orgs/${ORG}/empresa/dados`]}>
                <ConsoleModeProvider>
                    <Routes>
                        <Route
                            path="/orgs/:orgId/empresa/dados"
                            element={<CompanyScreen tab="data" />}
                        />
                    </Routes>
                </ConsoleModeProvider>
            </MemoryRouter>
        </AffordanceProvider>,
    );
}

async function companyPortrait() {
    new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}`, { status: 200, body: COMPANY })
        .install();
    const registry = new AffordanceRegistry();
    mount(registry);
    await waitFor(() => {
        if (!registry.has("company.name")) throw new Error("company affordances are not registered yet");
    });
    registry.get("company.name")?.onChange?.("Example Dental Clinic");
    await waitFor(() => {
        if (registry.get("company.save")?.enabled !== true) {
            throw new Error("the company form is not dirty yet");
        }
    });
    const screen: SnapshotScreen = { route: "company", level: "write" };
    const { snapshot, tokens } = serializeFor(screen, registry);
    const sample = { screen, portrait: snapshot, tokens };
    cleanup();
    vi.unstubAllGlobals();
    return sample;
}

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("Company portrait", () => {
    it("stays inside the token budget and exposes the company affordances", async () => {
        const sample = await companyPortrait();
        expect(
            sample.tokens,
            `portrait of ${sample.screen.route} uses ${sample.tokens} estimated tokens (budget ${BUDGET}):\n${sample.portrait}`,
        ).toBeLessThanOrEqual(BUDGET);
        expect(sample.portrait).toContain("company.name");
        expect(sample.portrait).toContain("company.save");
        expect(sample.portrait).toContain("risk=R1");
        expect(sample.portrait).toContain("company.retention");
    });
});
