import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { ConsoleModeProvider } from "../../components/shell/mode";
import type { KnowledgeRow } from "../../components/knowledge/libraryData";
import { FakeServer } from "../../testing/server";
import { KnowledgeScreen } from "./KnowledgeScreen";

const ORG = "org_knowledge_empty";

const library = vi.hoisted(() => ({
    rows: [] as KnowledgeRow[],
}));

vi.mock("../../components/knowledge/libraryData", async (importOriginal) => {
    const actual =
        await importOriginal<typeof import("../../components/knowledge/libraryData")>();
    return {
        ...actual,
        useKnowledgeLibrary: () => ({
            rows: library.rows,
            agents: [],
            groups: library.rows.map((row) => row.group),
            loading: false,
            error: null,
            reload: () => undefined,
            refresh: () => undefined,
            replaceGroup: () => undefined,
            removeGroup: () => undefined,
            replaceItem: () => undefined,
            removeItem: () => undefined,
            noteWarning: () => undefined,
            clearWarnings: () => undefined,
        }),
    };
});

vi.mock("../../session/Session", () => ({
    useSession: () => ({ session: { orgs: [] } }),
}));

const ROW: KnowledgeRow = {
    group: {
        id: "grp_policies",
        org_id: ORG,
        name: "Policies",
        description: "",
        status: "active",
        version: 1,
        created_at: 1,
        updated_at: 1,
        agents: [],
    },
    items: [],
    agents: [],
    snippets: 0,
    warning: null,
};

function mount() {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/knowledge`]}>
            <ConsoleModeProvider>
                <Routes>
                    <Route
                        path="/orgs/:orgId/knowledge"
                        element={<KnowledgeScreen />}
                    />
                </Routes>
            </ConsoleModeProvider>
        </MemoryRouter>,
    );
}

afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    library.rows = [];
});

describe("knowledge empty state", () => {
    it("offers the three ways to start and the suggestions", () => {
        mount();

        const region = screen.getByRole("region", {
            name: "No knowledge registered yet",
        });
        expect(region).toHaveAttribute("data-tone", "page");
        const status = within(region).getByRole("status");
        expect(
            within(status).getByRole("heading", {
                level: 2,
                name: "No knowledge registered yet",
            }),
        ).toBeInTheDocument();
        expect(
            within(status).getByText(/Upload your documents, paste site links/),
        ).toBeInTheDocument();

        for (const label of ["Upload first file", "Paste a site link", "Write an answer"]) {
            expect(screen.getByRole("button", { name: label })).toBeInTheDocument();
        }

        const suggestions = screen.getByRole("list", {
            name: "Start from an example",
        });
        expect(
            within(suggestions)
                .getAllByRole("listitem")
                .map(
                    (item) =>
                        item.querySelector(".poph-list-empty__option-name")?.textContent,
                ),
        ).toEqual(["Policies and hours", "Prices and insurance", "Frequently asked questions"]);
    });

    it("reports an empty search with a result tone and keeps both actions", () => {
        library.rows = [ROW];
        mount();

        fireEvent.change(screen.getByLabelText("Search groups or snippets"), {
            target: { value: "zzz" },
        });

        const region = screen.getByRole("region", {
            name: "No group or snippet found for “zzz”",
        });
        expect(region).toHaveAttribute("data-tone", "result");
        expect(
            within(region).getByRole("button", { name: "Clear filters" }),
        ).toBeInTheDocument();
        expect(
            within(region).getByRole("button", { name: "New snippet about “zzz”" }),
        ).toBeInTheDocument();

        fireEvent.click(within(region).getByRole("button", { name: "Clear filters" }));
        expect(
            screen.queryByRole("region", { name: /No group or snippet found/ }),
        ).toBeNull();
        expect(screen.getByLabelText("Search groups or snippets")).toHaveValue("");
    });

    it("warns persistently when search is not ready on the server", async () => {
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/capabilities`, {
                status: 200,
                body: {
                    llm: { configured: true, default_model: "model-a" },
                    search: { ready: false },
                    handoff: { native_tool: true },
                    contacts: { available: true },
                },
            })
            .install();
        mount();

        expect(
            await screen.findByText("Search is not set up on this server"),
        ).toBeInTheDocument();
        expect(
            screen.getByText(
                "Saved items will not be found until an administrator installs the search model.",
            ),
        ).toBeInTheDocument();
    });
});
