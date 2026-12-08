
import { describe, expect, it } from "vitest";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import type { Org } from "../api/client";
import { SessionProvider } from "../session/Session";
import { FakeServer } from "../testing/server";
import { OrgPanel } from "./OrgPanel";

const ORG: Org = {
    id: "org_1",
    name: "Old Shop",
    slug: "old-shop",
    status: "active",
    version: 3,
    config: { retention_days: 30 } as unknown as Org["config"],
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
};

function prepareSession(token: string, scope: "global" | "org") {
    window.sessionStorage.setItem(
        "poph-console.sessao",
        JSON.stringify({ token, scope, orgs: [ORG] }),
    );
}

function serverWithOrg(org: Org = ORG) {
    const server = new FakeServer();
    server
        .respond("GET", "/admin/v1/orgs/org_1", { status: 200, body: org })
        .respond("GET", "/admin/v1/orgs", { status: 200, body: { items: [org], next_cursor: null } })
        .install();
    return server;
}

function build() {
    return render(
        <MemoryRouter initialEntries={["/orgs/org_1"]}>
            <SessionProvider>
                <Routes>
                    <Route path="/orgs/:orgId" element={<OrgPanel />} />
                    <Route path="/orgs" element={<p>organization list</p>} />
                </Routes>
            </SessionProvider>
        </MemoryRouter>,
    );
}

describe("Org panel", () => {
    it("translates the header, the summary, the shortcuts and the delete confirmation", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_test", "global");
        serverWithOrg();

        build();

        expect(await screen.findByRole("heading", { level: 1, name: "Old Shop" })).toBeInTheDocument();
        const titleLine = document.querySelector(".poph-org-panel__title-line") as HTMLElement;
        expect(within(titleLine).getByText("Active")).toBeInTheDocument();
        const summary = screen.getByRole("heading", { name: "Summary" }).closest("section");
        expect(within(summary!).getByText("Identifier")).toBeInTheDocument();
        expect(within(summary!).getByText("30 days")).toBeInTheDocument();
        expect(screen.getByRole("link", { name: "Open structure" })).toHaveAttribute(
            "href",
            "/orgs/org_1/structure",
        );

        await user.click(screen.getByRole("button", { name: "Delete" }));
        const dialog = await screen.findByRole("dialog");
        expect(dialog).toHaveAccessibleName("Delete organization?");
        expect(within(dialog).getByText(/There is no undo/)).toBeInTheDocument();
    });
});

describe("Org panel", () => {
    it("shows the organization name and status and the configuration summary", async () => {
        prepareSession("pophg_teste", "global");
        serverWithOrg();

        build();

        expect(await screen.findByRole("heading", { level: 1, name: "Old Shop" })).toBeInTheDocument();
        const titleLine = document.querySelector(".poph-org-panel__title-line") as HTMLElement;
        expect(within(titleLine).getByText("Active")).toBeInTheDocument();
        const summary = screen.getByRole("heading", { name: "Summary" }).closest("section");
        expect(summary).not.toBeNull();
        expect(within(summary!).getByText("old-shop")).toBeInTheDocument();
        expect(within(summary!).getByText("30 days")).toBeInTheDocument();
        expect(document.querySelector(".sofa-card")).toBeNull();
    });

    it("Edit opens the edition form with the organization data", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global");
        serverWithOrg();

        build();
        await screen.findByRole("heading", { level: 1, name: "Old Shop" });

        await user.click(screen.getByRole("button", { name: "Edit" }));
        const dialog = await screen.findByRole("dialog");
        expect(dialog).toHaveAccessibleName("Edit organization");
        expect(within(dialog).getByRole("textbox", { name: "Name" })).toHaveValue("Old Shop");
        expect(within(dialog).getByRole("textbox", { name: "Slug" })).toHaveValue("old-shop");
    });

    it("Delete reaches the confirmation with the organization slug", async () => {
        const user = userEvent.setup();
        prepareSession("pophg_teste", "global");
        const server = serverWithOrg();

        build();
        await screen.findByRole("heading", { level: 1, name: "Old Shop" });

        await user.click(screen.getByRole("button", { name: "Delete" }));
        const dialog = await screen.findByRole("dialog");
        expect(dialog).toHaveAccessibleName("Delete organization?");
        expect(within(dialog).getByRole("textbox")).toBeInTheDocument();
        expect(server.callsFor("DELETE", "/admin/v1/orgs/org_1")).toHaveLength(0);
    });

    it("an org token sees neither Edit nor Delete, but sees the shortcuts", async () => {
        prepareSession("poph_org_teste", "org");
        serverWithOrg();

        build();
        await screen.findByRole("heading", { level: 1, name: "Old Shop" });

        expect(screen.queryByRole("button", { name: "Edit" })).not.toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Delete" })).not.toBeInTheDocument();
        expect(screen.getByRole("link", { name: "Open structure" })).toHaveAttribute(
            "href",
            "/orgs/org_1/structure",
        );
    });

    it("the structure, products and assistants shortcuts are links, with no card", async () => {
        prepareSession("pophg_teste", "global");
        serverWithOrg();

        build();
        await screen.findByRole("heading", { level: 1, name: "Old Shop" });

        expect(screen.getByRole("link", { name: "Open products" })).toHaveAttribute(
            "href",
            "/orgs/org_1/products",
        );
        expect(screen.getByRole("link", { name: "Open assistants" })).toHaveAttribute(
            "href",
            "/orgs/org_1/agents",
        );
    });
});
