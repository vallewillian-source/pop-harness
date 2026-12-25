import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
    AffordanceProvider,
    AffordanceRegistry,
    PauseController,
    serializeFor,
} from "../../assistant";
import { ConsoleModeProvider } from "../../components/shell/mode";
import { SessionProvider } from "../../session/Session";
import { FakeServer, apiError } from "../../testing/server";
import { CatalogScreen } from "./CatalogScreen";

const ORG = "org_products_portrait";
const BUDGET = 800;
const MODE_KEY = "poph-console.mode";

const PRODUCT = {
    id: "prod_portrait",
    org_id: ORG,
    category_id: "cat_portrait",
    name: "Example product",
    slug: "example-product",
    aliases: [],
    description: "",
    price_text: "",
    price_cents: 4500,
    unit: "",
    includes: "",
    excludes: "",
    conditions: "",
    tags: [],
    status: "active",
    version: 1,
    created_at: 1,
    updated_at: 1,
};

const CATEGORY = {
    id: "cat_portrait",
    org_id: ORG,
    name: "Example category",
    description: "",
    status: "active",
    version: 1,
    created_at: 1,
    updated_at: 1,
};

function productsServer(searchReady: boolean = true) {
    return new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/capabilities`, {
            status: 200,
            body: {
                llm: { configured: true, default_model: "model-a" },
                search: { ready: searchReady },
                handoff: { native_tool: true },
                contacts: { available: true },
            },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/products`, {
            status: 200,
            body: { items: [PRODUCT], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/categories`, {
            status: 200,
            body: { items: [CATEGORY] },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("POST", "/v1/auth/refresh", apiError(401, "unauthorized", "no session"))
        .respond("GET", "/admin/v1/ui-config", apiError(404, "not_found", "not configured"))
        .install();
}

function mount(registry: AffordanceRegistry) {
    render(
        <AffordanceProvider registry={registry} pause={new PauseController()}>
            <MemoryRouter initialEntries={[`/orgs/${ORG}/products`]}>
                <SessionProvider>
                    <ConsoleModeProvider>
                        <Routes>
                            <Route
                                path="/orgs/:orgId/products"
                                element={<CatalogScreen tab="products" />}
                            />
                        </Routes>
                    </ConsoleModeProvider>
                </SessionProvider>
            </MemoryRouter>
        </AffordanceProvider>,
    );
}

describe("Products portrait", () => {
    afterEach(() => {
        cleanup();
        vi.unstubAllGlobals();
        window.localStorage.removeItem(MODE_KEY);
    });

    it("fits the token budget and exposes the product affordances without customer data", async () => {
        window.localStorage.setItem(MODE_KEY, "advanced");
        productsServer();
        const registry = new AffordanceRegistry();
        mount(registry);

        await waitFor(() => {
            if (!registry.has("products.delete")) {
                throw new Error("product affordances are not registered yet");
            }
            if (registry.get("products.delete")?.visible !== true) {
                throw new Error("product list is still loading");
            }
        });

        expect(registry.get("products.delete")?.commit).toMatchObject({
            risk: "R3",
            destructive: true,
        });

        const closed = serializeFor({ route: "products", level: "write" }, registry);
        expect(closed.tokens, closed.snapshot).toBeLessThanOrEqual(BUDGET);
        expect(closed.snapshot).toContain("products.delete");

        const user = userEvent.setup();
        await user.click(screen.getByRole("button", { name: "New product" }));
        await user.type(
            await screen.findByRole("textbox", { name: "Product name" }),
            PRODUCT.name,
        );

        await waitFor(() => {
            const save = registry.get("products.save");
            if (save === undefined || save.visible !== true || save.enabled !== true) {
                throw new Error("product form is not ready");
            }
        });

        expect(registry.get("products.save")?.commit).toMatchObject({
            risk: "R1",
            destructive: false,
        });

        const open = serializeFor({ route: "products", level: "write" }, registry);
        expect(open.tokens, open.snapshot).toBeLessThanOrEqual(BUDGET);
        expect(open.tokens, open.snapshot).toBeLessThanOrEqual(2_000);
        for (const id of [
            "products.name",
            "products.price",
            "products.sku",
            "products.active",
            "products.save",
            "products.delete",
        ]) {
            expect(open.snapshot, `${id} is missing from the portrait`).toContain(id);
        }
        expect(open.snapshot).not.toMatch(/customer|conversation/i);
    });

    it("warns persistently when search is not ready on the server", async () => {
        productsServer(false);
        mount(new AffordanceRegistry());

        expect(
            await screen.findByText("Search is not set up on this server"),
        ).toBeInTheDocument();
        expect(
            screen.getByText(
                "Saved items will not be found until an administrator installs the search model.",
            ),
        ).toBeInTheDocument();
    });

    it("shows no search warning when search is ready", async () => {
        productsServer(true);
        mount(new AffordanceRegistry());

        await waitFor(() => {
            expect(screen.getByText("Example product")).toBeInTheDocument();
        });
        expect(
            screen.queryByText("Search is not set up on this server"),
        ).toBeNull();
    });
});
