
import { describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { DialogDeleteCategory } from "../components/DialogDeleteCategory";
import { waitForModalFocus } from "../testing/modal";
import { FakeServer, apiError } from "../testing/server";

const ORG = "org_1";

const category = {
    id: "cat_1",
    org_id: ORG,
    name: "Whitening",
    description: "",
    status: "active",
    version: 1,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
};

function build(onDelete = vi.fn(), onClose = vi.fn()) {
    return render(
        <DialogDeleteCategory
            opened
            onClose={onClose}
            org={ORG}
            category={category}
            onDelete={onDelete}
        />,
    );
}

function listProducts(products: Array<{ id: string; name: string; category_id: string }>) {
    return (call: { url: string }) => {
        if (call.url.includes("limit=")) {
            return apiError(400, "invalid_request", "invalid pagination parameters");
        }
        return { status: 200, body: { items: products, next_cursor: null } };
    };
}

function serverLinks(usedBy: Array<"ag_1" | "ag_2">, withProducts: boolean) {
    const all = [
        { id: "p1", name: "Laser whitening", category_id: "cat_1" },
        { id: "p2", name: "Consultation", category_id: "cat_2" },
        { id: "p3", name: "Home whitening", category_id: "cat_1" },
    ];
    const products = withProducts ? all : all.filter((product) => product.category_id !== "cat_1");
    const agents = [
        { id: "ag_1", name: "Attendant" },
        { id: "ag_2", name: "Triage" },
    ];
    return new FakeServer()
        .respond("GET", "/products?all=true", listProducts(products))
        .respond("GET", "/agents?limit", {
            status: 200,
            body: { items: agents, next_cursor: null },
        })
        .respond("GET", "/agents/ag_1", {
            status: 200,
            body: { ...agents[0], product_category_ids: usedBy.includes("ag_1") ? ["cat_1"] : [] },
        })
        .respond("GET", "/agents/ag_2", {
            status: 200,
            body: { ...agents[1], product_category_ids: usedBy.includes("ag_2") ? ["cat_1"] : [] },
        });
}

describe("DialogDeleteCategory", () => {
    it("a category with no links does not ask for force and deletes right away", async () => {
        const user = userEvent.setup();
        const onDelete = vi.fn();
        const onClose = vi.fn();
        const server = serverLinks([], false)
            .respond("DELETE", `/categories/cat_1`, { status: 204 })
            .install();

        build(onDelete, onClose);
        const dialog = await screen.findByRole("dialog", { name: "Delete category?" });
        await waitForModalFocus();

        expect(await within(dialog).findByText(/No product or assistant uses this category/)).toBeInTheDocument();
        expect(within(dialog).queryByRole("checkbox")).toBeNull();

        await user.type(within(dialog).getByRole("textbox"), "Whitening");
        await user.click(within(dialog).getByRole("button", { name: "Delete category" }));

        await waitFor(() => expect(onDelete).toHaveBeenCalledTimes(1));
        expect(onClose).toHaveBeenCalled();
        const [request] = server.callsFor("DELETE", "/categories/cat_1");
        expect(request?.url).not.toContain("force");
    });

    it("with products and assistants, shows the count, refuses without force and unlocks the extra confirmation", async () => {
        const user = userEvent.setup();
        const onDelete = vi.fn();
        const server = serverLinks(["ag_1"], true)
            .respond("DELETE", `/categories/cat_1`, (call) => {
                if (call.url.includes("force=true")) return { status: 204 };
                return apiError(
                    409,
                    "conflict",
                    "the category has 2 product(s) and 1 assistant(s) linked; deleting removes its products and removes the category from the assistants. To confirm, repeat with force=true",
                    { products: 2, agents: 1 },
                );
            })
            .install();

        build(onDelete);
        const dialog = await screen.findByRole("dialog", { name: "Delete category?" });
        await waitForModalFocus();

        expect(await within(dialog).findByText(/Laser whitening, Home whitening/)).toBeInTheDocument();
        expect(within(dialog).getByText("Attendant")).toBeInTheDocument();
        expect(within(dialog).queryByText("Consultation")).toBeNull();
        expect(within(dialog).queryByText("Triage")).toBeNull();

        const confirm = within(dialog).getByRole("button", { name: "Delete category" });
        await user.type(within(dialog).getByRole("textbox"), "Whitening");
        await user.click(confirm);

        expect(
            await within(dialog).findByText(/the category has 2 product\(s\) and 1 assistant\(s\) linked/),
        ).toBeInTheDocument();
        expect(within(dialog).getByText(/code: conflict/)).toBeInTheDocument();
        expect(onDelete).not.toHaveBeenCalled();
        expect(server.callsFor("DELETE", "/categories/cat_1")[0]?.url).not.toContain("force");
        expect(dialog).toBeInTheDocument();

        const extra = within(dialog).getByRole("checkbox", {
            name: /Also delete the 2 products in this category/,
        });
        await user.click(extra);
        await user.click(confirm);

        await waitFor(() => expect(onDelete).toHaveBeenCalledTimes(1));
        const requests = server.callsFor("DELETE", "/categories/cat_1");
        expect(requests.at(-1)?.url).toContain("force=true");
        expect(requests).toHaveLength(2);
    });
});

describe("DialogDeleteCategory product count", () => {
    it("reads every product page with the cursor only, never sending limit, and counts both", async () => {
        const server = new FakeServer()
            .respond("GET", "/products?all=true", (call) => {
                if (call.url.includes("limit=")) {
                    return apiError(400, "invalid_request", "invalid pagination parameters");
                }
                if (call.url.includes("cursor=cur_1")) {
                    return {
                        status: 200,
                        body: {
                            items: [{ id: "p3", name: "Home whitening", category_id: "cat_1" }],
                            next_cursor: null,
                        },
                    };
                }
                return {
                    status: 200,
                    body: {
                        items: [{ id: "p1", name: "Laser whitening", category_id: "cat_1" }],
                        next_cursor: "cur_1",
                    },
                };
            })
            .respond("GET", "/agents?limit", {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("DELETE", "/categories/cat_1", { status: 204 })
            .install();

        render(
            <DialogDeleteCategory
                opened
                onClose={vi.fn()}
                org={ORG}
                category={category}
                onDelete={vi.fn()}
            />,
        );
        const dialog = await screen.findByRole("dialog", { name: "Delete category?" });

        expect(
            await within(dialog).findByText(/This category has 2 products/),
        ).toBeInTheDocument();
        expect(within(dialog).getByText(/Laser whitening, Home whitening/)).toBeInTheDocument();
        expect(within(dialog).queryByText(/Could not count/)).toBeNull();

        const listings = server.callsFor("GET", "/products?all=true");
        expect(listings).toHaveLength(2);
        expect(listings.every((call) => !call.url.includes("limit="))).toBe(true);
        expect(listings[1]?.url).toContain("cursor=cur_1");
    });

});
