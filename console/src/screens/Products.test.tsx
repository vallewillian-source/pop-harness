
import { describe, expect, it } from "vitest";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { FakeServer, apiError } from "../testing/server";
import { Products } from "./Products";

const ORG = "org_1";
const BASE = `/admin/v1/orgs/${ORG}`;

function product(id: string, name: string, category: string, sobrescrito: Record<string, unknown> = {}) {
    return {
        id,
        org_id: ORG,
        category_id: category,
        name: name,
        slug: name.toLowerCase().replace(/\s+/g, "-"),
        aliases: [],
        description: "",
        price_text: "R$ 450,00",
        price_cents: 45000,
        unit: "",
        includes: "",
        excludes: "",
        conditions: "",
        tags: [],
        status: "active",
        version: 1,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        ...sobrescrito,
    };
}

function category(id: string, name: string) {
    return { id, org_id: ORG, name: name, description: "", status: "active", version: 1, created_at: 0, updated_at: 0 };
}

const PRODUCTS = [
    product("prod_1", "Dental whitening", "cat_1", { aliases: ["whitening"], unit: "per session" }),
    product("prod_2", "Unit implant", "cat_2", {
        status: "inactive",
        price_cents: 320000,
        price_text: "R$ 3.200,00",
    }),
];

const CATEGORIES = [category("cat_1", "Orthodontics"), category("cat_2", "Implants")];

const AGENTS = [
    { id: "ag_1", org_id: ORG, name: "Atendente geral", product_category_ids: [] },
    { id: "ag_2", org_id: ORG, name: "Ortodontia", product_category_ids: ["cat_1"] },
];

function serverDefault(products = PRODUCTS, categories = CATEGORIES) {
    return new FakeServer()
        .respond("GET", `${BASE}/agents/ag_1`, { status: 200, body: AGENTS[0] })
        .respond("GET", `${BASE}/agents/ag_2`, { status: 200, body: AGENTS[1] })
        .respond("GET", `${BASE}/agents`, {
            status: 200,
            body: { items: AGENTS.map(({ id, name }) => ({ id, name })), next_cursor: null },
        })
        .respond("GET", `${BASE}/products`, {
            status: 200,
            body: { items: products, next_cursor: null },
        })
        .respond("GET", `${BASE}/categories`, {
            status: 200,
            body: { items: categories, next_cursor: null },
        })
        .respond("GET", BASE, { status: 200, body: { id: ORG, name: "Test Clinic" } })
        .install();
}

function build() {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/products`]}>
            <Routes>
                <Route path="/orgs/:orgId/products" element={<Products />} />
                <Route path="/orgs/:orgId/structure" element={<p>structure screen</p>} />
            </Routes>
        </MemoryRouter>,
    );
}

function rowOf(name: string): HTMLElement {
    return screen.getByText(name).closest("tr") as HTMLElement;
}

describe("Products", () => {
    it("lists every status with no limit and counts the assistants that offer each product", async () => {
        const server = serverDefault();
        build();

        expect(await screen.findByText("Dental whitening")).toBeInTheDocument();
        expect(screen.getByText("Unit implant")).toBeInTheDocument();
        expect(screen.getByText("also: whitening")).toBeInTheDocument();

        const [listing] = server.callsFor("GET", `${BASE}/products`);
        expect(listing?.url).toContain("all=true");
        expect(listing?.url).not.toContain("limit");

        expect(within(rowOf("Dental whitening")).getByText("2 assistants")).toBeInTheDocument();
        expect(within(rowOf("Unit implant")).getByText("1 assistant")).toBeInTheDocument();
    });

    it("filters by status, by category and by name (including another name)", async () => {
        const user = userEvent.setup();
        serverDefault();
        build();
        await screen.findByText("Dental whitening");

        await user.selectOptions(screen.getByRole("combobox", { name: "Status" }), "inactive");
        expect(screen.queryByText("Dental whitening")).not.toBeInTheDocument();
        expect(screen.getByText("Unit implant")).toBeInTheDocument();

        await user.selectOptions(screen.getByRole("combobox", { name: "Status" }), "todas");
        await user.selectOptions(screen.getByRole("combobox", { name: "Category" }), "cat_1");
        expect(screen.getByText("Dental whitening")).toBeInTheDocument();
        expect(screen.queryByText("Unit implant")).not.toBeInTheDocument();

        await user.selectOptions(screen.getByRole("combobox", { name: "Category" }), "todas");
        await user.type(screen.getByRole("textbox", { name: "Search by name" }), "WHITEN");
        expect(screen.getByText("Dental whitening")).toBeInTheDocument();
        expect(screen.queryByText("Unit implant")).not.toBeInTheDocument();
    });

    it("with no product matching the filter, shows the empty state with clear filters", async () => {
        const user = userEvent.setup();
        serverDefault();
        build();
        await screen.findByText("Dental whitening");

        await user.type(screen.getByRole("textbox", { name: "Search by name" }), "zzz");
        expect(await screen.findByText("No products match these filters")).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Clear filters" }));
        expect(await screen.findByText("Dental whitening")).toBeInTheDocument();
    });

    it("with no product registered and with a category, offers to create the first one", async () => {
        serverDefault([], CATEGORIES);
        build();
        expect(await screen.findByText("No products registered")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Create first product" })).toBeInTheDocument();
    });

    it("with no category, the empty state sends to Structure before creating a product", async () => {
        const user = userEvent.setup();
        serverDefault([], []);
        build();
        expect(await screen.findByText("No products registered")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "New product" })).toBeDisabled();

        await user.click(screen.getByRole("button", { name: "Go to Structure" }));
        expect(await screen.findByText("structure screen")).toBeInTheDocument();
    });

    it("a product load failure shows the error with try again, without taking the screen down", async () => {
        new FakeServer()
            .respond("GET", `${BASE}/products`, apiError(500, "internal", "internal failure while listing"))
            .respond("GET", `${BASE}/categories`, { status: 200, body: { items: CATEGORIES, next_cursor: null } })
            .respond("GET", `${BASE}/agents`, { status: 200, body: { items: [], next_cursor: null } })
            .respond("GET", BASE, { status: 200, body: { id: ORG, name: "Test Clinic" } })
            .install();
        build();

        expect(await screen.findByText("Could not load products")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
        expect(screen.getByRole("heading", { name: "Products" })).toBeInTheDocument();
    });

    it("changing the price in cents updates the price the list shows, without resending the old text", async () => {
        const user = userEvent.setup();
        const server = serverDefault();
        server.respond("PATCH", `${BASE}/products/prod_1`, {
            status: 200,
            body: product("prod_1", "Dental whitening", "cat_1", {
                price_cents: 50000,
                price_text: "R$ 500,00",
                version: 2,
            }),
        });
        build();
        await screen.findByText("Dental whitening");
        expect(within(rowOf("Dental whitening")).getByText("R$ 450,00")).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Edit product Dental whitening" }));
        const price = await screen.findByRole("textbox", { name: "Price (BRL)" });
        await user.clear(price);
        await user.type(price, "500");
        await user.click(screen.getByRole("button", { name: "Save changes" }));

        expect(await within(rowOf("Dental whitening")).findByText("R$ 500,00")).toBeInTheDocument();
        expect(within(rowOf("Dental whitening")).queryByText("R$ 450,00")).not.toBeInTheDocument();
        const [patch] = server.callsFor("PATCH", `${BASE}/products/prod_1`);
        expect(patch?.body).toMatchObject({ price_cents: 50000, price_text: "" });
    });

    it("the catalog is a flat section with a continuous table, with no card", async () => {
        serverDefault();
        const { container } = build();
        await screen.findByText("Dental whitening");

        expect(screen.getByRole("heading", { level: 2, name: "Catalog" })).toBeInTheDocument();
        expect(container.querySelector(".sofa-card")).toBeNull();
        expect(container.querySelector(".poph-products__table table")).not.toBeNull();
        expect(within(rowOf("Dental whitening")).getByText("Active")).toBeInTheDocument();
    });

    it("renders the catalog", async () => {
        serverDefault();
        build();

        await screen.findByText("Dental whitening");
        expect(screen.getByRole("heading", { level: 1, name: "Products" })).toBeInTheDocument();
        expect(screen.getByRole("heading", { level: 2, name: "Catalog" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "New product" })).toBeInTheDocument();
        expect(screen.getByRole("columnheader", { name: "Offering assistants" })).toBeInTheDocument();
        expect(within(rowOf("Dental whitening")).getByText("Active")).toBeInTheDocument();

        expect(within(rowOf("Dental whitening")).getByText("Active")).toBeInTheDocument();
    });
});

