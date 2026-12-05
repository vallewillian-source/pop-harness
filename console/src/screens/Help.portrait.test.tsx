import { cleanup, render, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { describe, expect, it } from "vitest";
import {
    AffordanceProvider,
    AffordanceRegistry,
    PauseController,
    serializeFor,
    type SnapshotScreen,
} from "../assistant";
import { ConsoleModeProvider } from "../components/shell/mode";
import { Help } from "./Help";

const ORG = "org_portrait";
const BUDGET = 800;

function mount(registry: AffordanceRegistry): void {
    render(
        <AffordanceProvider registry={registry} pause={new PauseController()}>
            <MemoryRouter initialEntries={[`/orgs/${ORG}/ajuda`]}>
                <ConsoleModeProvider>
                    <Routes>
                        <Route path="/orgs/:orgId/ajuda" element={<Help />} />
                    </Routes>
                </ConsoleModeProvider>
            </MemoryRouter>
        </AffordanceProvider>,
    );
}

async function helpPortrait() {
    const registry = new AffordanceRegistry();
    mount(registry);
    await waitFor(() => {
        if (!registry.has("help.topic")) throw new Error("help affordances are not registered yet");
        if ((registry.get("help.topic")?.total ?? 0) === 0) throw new Error("topics are still loading");
    });
    const screen: SnapshotScreen = { route: "help", level: "read" };
    const { snapshot, tokens } = serializeFor(screen, registry);
    const sample = { screen, portrait: snapshot, tokens };
    cleanup();
    return sample;
}

describe("Help portrait", () => {
    it("stays inside the token budget and exposes the topic and search affordances", async () => {
        const sample = await helpPortrait();
        expect(
            sample.tokens,
            `portrait of ${sample.screen.route} uses ${sample.tokens} estimated tokens (budget ${BUDGET}):\n${sample.portrait}`,
        ).toBeLessThanOrEqual(BUDGET);
        expect(sample.portrait).toContain("help.topic");
        expect(sample.portrait).toContain("help.search");
    });
});
