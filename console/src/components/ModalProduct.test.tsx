
import { describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { Product } from "../api/products";
import { waitForModalFocus } from "../testing/modal";
import { FakeServer, apiError } from "../testing/server";
import { ModalProduct, centsOf, formatBRL, listOf, brlOf } from "../components/ModalProduct";

const ORG = "org_1";
const CATEGORIES = [
    { id: "cat_1", org_id: ORG, name: "Orthodontics", description: "", status: "active", version: 1, created_at: 0, updated_at: 0 },
    { id: "cat_2", org_id: ORG, name: "Implants", description: "", status: "active", version: 1, created_at: 0, updated_at: 0 },
];

function productBase(sobrescrito: Partial<Product> = {}): Product {
    return {
        id: "prod_1",
        org_id: ORG,
        category_id: "cat_1",
        name: "Dental whitening",
        slug: "dental-whitening",
        aliases: ["whitening"],
        description: "",
        price_text: "R$ 450,00",
        price_cents: 45000,
        unit: "per session",
        includes: "",
        excludes: "",
        conditions: "",
        tags: ["aesthetics"],
        status: "active",
        version: 2,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        ...sobrescrito,
    };
}

function field(name: string): HTMLElement {
    return screen.getByRole("textbox", { name: name });
}

function build(props: Partial<React.ComponentProps<typeof ModalProduct>> = {}) {
    const onSave = vi.fn();
    const onClose = vi.fn();
    render(
        <ModalProduct
            org={ORG}
            opened
            product={null}
            categories={CATEGORIES}
            onClose={onClose}
            onSave={onSave}
            {...props}
        />,
    );
    return { onSave, onClose };
}

describe("price conversion and lists", () => {
    it("aceita 450, 450,00, 1.234,50 e R$ 450 e devolve centavos", () => {
        expect(centsOf("450")).toBe(45000);
        expect(centsOf("450,00")).toBe(45000);
        expect(centsOf("1.234,50")).toBe(123450);
        expect(centsOf("R$ 450")).toBe(45000);
        expect(centsOf("")).toBe(0);
        expect(centsOf("abc")).toBeNull();
        expect(centsOf("1,234")).toBeNull();
    });

    it("shows cents as reais with a comma and splits lists by comma", () => {
        expect(brlOf(45000)).toBe("450,00");
        expect(listOf(" a, ,b ,, c ")).toEqual(["a", "b", "c"]);
    });

    it("formats the calculated text in the server pattern (with a thousands separator)", () => {
        expect(formatBRL(890000)).toBe("R$ 8.900,00");
        expect(formatBRL(245000)).toBe("R$ 2.450,00");
        expect(formatBRL(18000)).toBe("R$ 180,00");
        expect(formatBRL(0)).toBe("R$ 0,00");
        expect(formatBRL(99)).toBe("R$ 0,99");
        expect(formatBRL(100000000)).toBe("R$ 1.000.000,00");
    });
});

describe("ModalProduct", () => {
    it("creates the product with the API body (cents, lists, no status and no empty slug)", async () => {
        const user = userEvent.setup();
        const created = productBase({ id: "prod_9", name: "Unit implant", price_cents: 320000 });
        const server = new FakeServer()
            .respond("POST", `/admin/v1/orgs/${ORG}/products`, { status: 201, body: created })
            .install();
        const { onSave, onClose } = build();
        await waitForModalFocus();

        await user.selectOptions(screen.getByRole("combobox", { name: "Category" }), "cat_2");
        await user.type(field("Name"), "Unit implant");
        await user.type(field("Other names"), "implant, pin, simple implant");
        await user.type(field("Price (BRL)"), "3.200,00");
        await user.type(field("Search tags"), "surgery");
        await user.click(screen.getByRole("button", { name: "Create product" }));

        await waitFor(() => expect(onSave).toHaveBeenCalledWith(created));
        expect(onClose).toHaveBeenCalled();
        const [request] = server.callsFor("POST", "/products");
        expect(request?.body).toEqual({
            category_id: "cat_2",
            name: "Unit implant",
            aliases: ["implant", "pin", "simple implant"],
            description: "",
            price_text: "",
            price_cents: 320000,
            unit: "",
            includes: "",
            excludes: "",
            conditions: "",
            tags: ["surgery"],
        });
        expect(request?.body).not.toHaveProperty("status");
        expect(request?.body).not.toHaveProperty("slug");
    });

    it("on creation there is no Status field, which the API refuses", async () => {
        new FakeServer().install();
        build();
        expect(await screen.findByRole("dialog", { name: "New product" })).toBeInTheDocument();
        expect(screen.queryByRole("combobox", { name: "Status" })).not.toBeInTheDocument();
    });

    it("no category, empty name and invalid price do not call the API and mark the fields", async () => {
        const user = userEvent.setup();
        const server = new FakeServer().install();
        build();
        await waitForModalFocus();

        await user.type(field("Price (BRL)"), "abc");
        await user.click(screen.getByRole("button", { name: "Create product" }));

        expect(await screen.findByText("choose the product category")).toBeInTheDocument();
        expect(screen.getByText("enter the product name")).toBeInTheDocument();
        expect(screen.getByText("use the format 450 or 450.00 (amount in BRL)")).toBeInTheDocument();
        expect(server.calls).toHaveLength(0);
    });

    it("a field error from the API (repeated slug) appears on the Identifier field", async () => {
        const user = userEvent.setup();
        new FakeServer()
            .respond(
                "POST",
                `/admin/v1/orgs/${ORG}/products`,
                apiError(400, "validation_error", "field `slug` is invalid", {
                    field: "slug",
                    reason: "a product with this identifier already exists in this org",
                }),
            )
            .install();
        build();
        await waitForModalFocus();

        await user.selectOptions(screen.getByRole("combobox", { name: "Category" }), "cat_1");
        await user.type(field("Name"), "Whitening");
        await user.type(field("Identifier (slug)"), "dental-whitening");
        await user.click(screen.getByRole("button", { name: "Create product" }));

        expect(
            await screen.findByText("a product with this identifier already exists in this org"),
        ).toBeInTheDocument();
    });

    it("editing sends If-Match and the status; on 412 it re-reads, keeps what was typed and saves with the new version", async () => {
        const user = userEvent.setup();
        const onSave = vi.fn();
        let attempt = 0;
        const server = new FakeServer()
            .respond("PATCH", `/admin/v1/orgs/${ORG}/products/prod_1`, () => {
                attempt += 1;
                if (attempt === 1) {
                    return apiError(412, "version_conflict", "product changed since the read", {
                        current_version: 3,
                        expected_version: 2,
                    });
                }
                return { status: 200, body: productBase({ version: 4, name: "Home whitening" }) };
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/products/prod_1`, {
                status: 200,
                body: productBase({ version: 3, price_cents: 50000, price_text: "R$ 500,00" }),
            })
            .install();
        build({ product: productBase(), onSave });
        await waitForModalFocus();

        expect(screen.queryByRole("combobox", { name: "Status" })).toBeInTheDocument();
        await user.clear(field("Name"));
        await user.type(field("Name"), "Home whitening");
        await user.click(screen.getByRole("button", { name: "Save changes" }));

        expect(await screen.findByText(/Someone else saved this product/)).toBeInTheDocument();
        expect(screen.getByText(/\(now at version 3\)/)).toBeInTheDocument();
        expect(field("Name")).toHaveValue("Home whitening");

        await user.click(screen.getByRole("button", { name: "Save changes" }));
        await waitFor(() => expect(onSave).toHaveBeenCalled());

        const patches = server.callsFor("PATCH", "/products/prod_1");
        expect(patches).toHaveLength(2);
        expect(patches[0]?.headers["if-match"]).toBe("2");
        expect(patches[1]?.headers["if-match"]).toBe("3");
        expect(patches[1]?.body).toMatchObject({
            name: "Home whitening",
            price_cents: 45000,
            status: "active",
        });
        expect(patches[1]?.body).not.toHaveProperty("slug");
        expect(patches[1]?.body).toMatchObject({ price_text: "" });
    });
});

describe("price as the customer sees it", () => {
    const URL_PRODUCT = `/admin/v1/orgs/${ORG}/products/prod_1`;

    it("editing without touching the price sends no text and shows what the customer sees", async () => {
        const user = userEvent.setup();
        const server = new FakeServer()
            .respond("PATCH", URL_PRODUCT, { status: 200, body: productBase({ version: 3 }) })
            .install();
        build({ product: productBase() });
        await waitForModalFocus();

        expect(field("Price as customer sees it")).toHaveValue("");
        expect(screen.getByText(/As customer sees it: R\$ 450,00\./)).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Save changes" }));
        await waitFor(() => expect(server.callsFor("PATCH", "/products/prod_1")).toHaveLength(1));

        const [patch] = server.callsFor("PATCH", "/products/prod_1");
        expect(patch?.body).not.toHaveProperty("price_text");
        expect(patch?.body).toMatchObject({ price_cents: 45000 });
    });

    it("changing only the cents sends empty text, the preview follows and the list gets the new price", async () => {
        const user = userEvent.setup();
        const onSave = vi.fn();
        const server = new FakeServer()
            .respond("PATCH", URL_PRODUCT, {
                status: 200,
                body: productBase({ version: 3, price_cents: 50000, price_text: "R$ 500,00" }),
            })
            .install();
        build({ product: productBase(), onSave });
        await waitForModalFocus();

        await user.clear(field("Price (BRL)"));
        await user.type(field("Price (BRL)"), "500");
        expect(screen.getByText(/As customer sees it: R\$ 500,00\./)).toBeInTheDocument();
        expect(screen.getByText(/Price changed/)).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Save changes" }));
        await waitFor(() => expect(onSave).toHaveBeenCalled());

        const [patch] = server.callsFor("PATCH", "/products/prod_1");
        expect(patch?.body).toMatchObject({ price_cents: 50000, price_text: "" });
        expect(onSave).toHaveBeenCalledWith(expect.objectContaining({ price_text: "R$ 500,00" }));
    });

    it("text typed by the operator goes in the body as typed", async () => {
        const user = userEvent.setup();
        const server = new FakeServer()
            .respond("PATCH", URL_PRODUCT, { status: 200, body: productBase({ version: 3 }) })
            .install();
        build({ product: productBase({ price_cents: 32000, price_text: "R$ 320,00" }) });
        await waitForModalFocus();

        await user.type(field("Price as customer sees it"), "R$ 320,00 per visit");
        expect(screen.getByText(/As customer sees it: R\$ 320,00 per visit\./)).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Save changes" }));
        await waitFor(() => expect(server.callsFor("PATCH", "/products/prod_1")).toHaveLength(1));

        const [patch] = server.callsFor("PATCH", "/products/prod_1");
        expect(patch?.body).toMatchObject({ price_cents: 32000, price_text: "R$ 320,00 per visit" });
    });

    it("erasing the typed text sends empty and the preview goes back to the calculated amount", async () => {
        const user = userEvent.setup();
        const server = new FakeServer()
            .respond("PATCH", URL_PRODUCT, { status: 200, body: productBase({ version: 3 }) })
            .install();
        build({ product: productBase({ price_cents: 32000, price_text: "R$ 320,00" }) });
        await waitForModalFocus();

        await user.type(field("Price as customer sees it"), "x");
        await user.clear(field("Price as customer sees it"));
        expect(screen.getByText(/As customer sees it: R\$ 320,00\./)).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Save changes" }));
        await waitFor(() => expect(server.callsFor("PATCH", "/products/prod_1")).toHaveLength(1));

        const [patch] = server.callsFor("PATCH", "/products/prod_1");
        expect(patch?.body).toMatchObject({ price_text: "" });
    });

    it("with its own text stored, the button makes the text be calculated from the amount again", async () => {
        const user = userEvent.setup();
        const server = new FakeServer()
            .respond("PATCH", URL_PRODUCT, { status: 200, body: productBase({ version: 3 }) })
            .install();
        build({ product: productBase({ price_cents: 32000, price_text: "R$ 320,00 per visit" }) });
        await waitForModalFocus();

        expect(screen.getByText(/As customer sees it: R\$ 320,00 per visit\./)).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Reset to calculate text from amount" }));
        expect(screen.getByText(/As customer sees it: R\$ 320,00\./)).toBeInTheDocument();
        expect(
            screen.queryByRole("button", { name: "Reset to calculate text from amount" }),
        ).not.toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Save changes" }));
        await waitFor(() => expect(server.callsFor("PATCH", "/products/prod_1")).toHaveLength(1));
        expect(server.callsFor("PATCH", "/products/prod_1")[0]?.body).toMatchObject({
            price_text: "",
        });
    });

    it("renders the fields, the statuses and the validation", async () => {
        const user = userEvent.setup();
        build();
        await waitForModalFocus();

        expect(screen.getByRole("heading", { name: "New product" })).toBeInTheDocument();
        expect(screen.getByRole("option", { name: "Choose a category" })).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Create product" }));
        expect(await screen.findByText("choose the product category")).toBeInTheDocument();
        expect(screen.getByText("enter the product name")).toBeInTheDocument();

        expect(screen.getByRole("button", { name: "Create product" })).toBeInTheDocument();
    });
});

