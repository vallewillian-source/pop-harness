
import { describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { Product } from "../api/products";
import { waitForModalFocus } from "../testing/modal";
import { FakeServer, apiError } from "../testing/server";
import { DialogDeleteProduct } from "../components/DialogDeleteProduct";

const ORG = "org_1";
const PRODUCT: Product = {
    id: "prod_1",
    org_id: ORG,
    category_id: "cat_1",
    name: "Dental whitening",
    slug: "dental-whitening",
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
    version: 2,
    created_at: 0,
    updated_at: 0,
};

function build(agentsSee: number | null, onDelete = vi.fn(), onClose = vi.fn()) {
    render(
        <DialogDeleteProduct
            opened
            onClose={onClose}
            org={ORG}
            product={PRODUCT}
            agentsSee={agentsSee}
            onDelete={onDelete}
        />,
    );
    return { onDelete, onClose };
}

function refusalCart(items: number, carts: number) {
    return apiError(
        409,
        "conflict",
        `the product is in ${items} item(s) across ${carts} cart(s); deleting leaves those items as "product removed from catalog" (the recorded price stays). To confirm, repeat with force=true`,
        { cart_items: items, carts: carts },
    );
}

describe("DialogDeleteProduct", () => {
    it("tells how many assistants stop offering the product and only unlocks with the exact name", async () => {
        const user = userEvent.setup();
        build(2);
        await waitForModalFocus();

        expect(screen.getByText(/2 assistants offer this product/)).toBeInTheDocument();
        const confirm = screen.getByRole("button", { name: "Delete product" });
        expect(confirm).toBeDisabled();

        await user.type(screen.getByLabelText(/Type/i), "Dental");
        expect(confirm).toBeDisabled();

        await user.clear(screen.getByLabelText(/Type/i));
        await user.type(screen.getByLabelText(/Type/i), "Dental whitening");
        expect(confirm).toBeEnabled();
    });

    it("with no assistant offering it, says so instead of counting", async () => {
        build(0);
        expect(await screen.findByText("No assistant offers this product today.")).toBeInTheDocument();
    });

    it("when the assistant read failed, warns instead of loading forever", async () => {
        build(null);
        expect(await screen.findByText(/Could not count the assistants/)).toBeInTheDocument();
    });

    it("sends the DELETE without force, calls onDelete with the index warning and closes", async () => {
        const user = userEvent.setup();
        const server = new FakeServer()
            .respond("DELETE", `/admin/v1/orgs/${ORG}/products/prod_1`, {
                status: 200,
                body: {
                    deleted: true,
                    index_warning: "product index not updated; run product reindex",
                },
            })
            .install();
        const { onDelete } = build(1);
        await waitForModalFocus();

        await user.type(screen.getByLabelText(/Type/i), "Dental whitening");
        await user.click(screen.getByRole("button", { name: "Delete product" }));

        await waitFor(() =>
            expect(onDelete).toHaveBeenCalledWith(
                "product index not updated; run product reindex",
            ),
        );
        const [request] = server.callsFor("DELETE", "/products/prod_1");
        expect(request?.url).not.toContain("force");
    });

    it("when the API refuses, shows the real reason and does not close", async () => {
        const user = userEvent.setup();
        new FakeServer()
            .respond(
                "DELETE",
                `/admin/v1/orgs/${ORG}/products/prod_1`,
                apiError(404, "not_found", "product `prod_1` not found"),
            )
            .install();
        const { onDelete } = build(0);
        await waitForModalFocus();

        await user.type(screen.getByLabelText(/Type/i), "Dental whitening");
        await user.click(screen.getByRole("button", { name: "Delete product" }));

        expect(await screen.findByText("product `prod_1` not found")).toBeInTheDocument();
        expect(screen.getByText("code: not_found")).toBeInTheDocument();
        expect(onDelete).not.toHaveBeenCalled();
    });

    it("with cart items, the first attempt goes without force; the 409 shows the count, deletes nothing and unlocks the extra confirmation", async () => {
        const user = userEvent.setup();
        const server = new FakeServer()
            .respond("DELETE", `/admin/v1/orgs/${ORG}/products/prod_1`, (call) =>
                call.url.includes("force=true")
                    ? { status: 200, body: { deleted: true, index_warning: null } }
                    : refusalCart(3, 2),
            )
            .install();
        const { onDelete, onClose } = build(1);
        const dialog = await screen.findByRole("dialog", { name: "Delete product?" });
        await waitForModalFocus();
        expect(within(dialog).queryByRole("checkbox")).toBeNull();

        await user.type(screen.getByLabelText(/Type/i), "Dental whitening");
        await user.click(screen.getByRole("button", { name: "Delete product" }));

        expect(await within(dialog).findByText(/the product is in 3 item\(s\) across 2 cart\(s\)/)).toBeInTheDocument();
        expect(within(dialog).getByText("code: conflict")).toBeInTheDocument();
        expect(
            within(dialog).getByText(/This product is in 3 items across 2 carts/),
        ).toBeInTheDocument();
        expect(onDelete).not.toHaveBeenCalled();
        expect(onClose).not.toHaveBeenCalled();
        expect(dialog).toBeInTheDocument();
        expect(server.callsFor("DELETE", "/products/prod_1")[0]?.url).not.toContain("force");

        const extra = within(dialog).getByRole("checkbox", {
            name: /Delete anyway: 3 cart items will remain/,
        });
        await user.click(extra);
        await user.click(screen.getByRole("button", { name: "Delete product" }));

        await waitFor(() => expect(onDelete).toHaveBeenCalledWith(null));
        expect(onClose).toHaveBeenCalled();
        const requests = server.callsFor("DELETE", "/products/prod_1");
        expect(requests).toHaveLength(2);
        expect(requests.at(-1)?.url).toContain("force=true");
    });

    it("on the second step, Esc closes without deleting", async () => {
        const user = userEvent.setup();
        const server = new FakeServer()
            .respond("DELETE", `/admin/v1/orgs/${ORG}/products/prod_1`, refusalCart(1, 1))
            .install();
        const { onDelete, onClose } = build(0);
        await waitForModalFocus();

        await user.type(screen.getByLabelText(/Type/i), "Dental whitening");
        await user.click(screen.getByRole("button", { name: "Delete product" }));
        expect(await screen.findByText(/This product is in 1 item across 1 cart/)).toBeInTheDocument();
        expect(screen.getByRole("checkbox", { name: /Delete anyway/ })).toBeInTheDocument();

        await user.keyboard("{Escape}");
        await waitFor(() => expect(onClose).toHaveBeenCalled());
        expect(onDelete).not.toHaveBeenCalled();
        expect(server.callsFor("DELETE", "/products/prod_1")).toHaveLength(1);
    });

});
