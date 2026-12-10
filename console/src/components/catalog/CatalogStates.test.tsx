import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CatalogEmpty, type CatalogEmptyProps } from "./CatalogStates";

afterEach(() => {
    cleanup();
});

function mount(props: Partial<CatalogEmptyProps> = {}) {
    return render(<CatalogEmpty kind="products" search="" {...props} />);
}

describe("catalog empty state", () => {
    it("invites the user to add the first product with a page tone", () => {
        const add = vi.fn();
        mount({ action: { label: "Add first product", onClick: add } });

        const region = screen.getByRole("region", { name: "No product added yet" });
        expect(region).toHaveAttribute("data-tone", "page");
        const status = within(region).getByRole("status");
        expect(status).toHaveAttribute("aria-live", "polite");
        expect(
            within(status).getByRole("heading", {
                level: 2,
                name: "No product added yet",
            }),
        ).toBeInTheDocument();
        expect(
            within(status).getByText(/Add your services, visits or products/),
        ).toBeInTheDocument();

        fireEvent.click(screen.getByRole("button", { name: "Add first product" }));
        expect(add).toHaveBeenCalledTimes(1);
    });

    it("keeps both actions when the products filter has no result", () => {
        const clear = vi.fn();
        const create = vi.fn();
        mount({
            kind: "filtered-products",
            search: "insulin",
            action: { label: "Clear filters", onClick: clear },
            secondaryAction: {
                label: "New product “insulin”",
                onClick: create,
            },
        });

        expect(
            screen.getByRole("region", { name: "No product found for “insulin”" }),
        ).toHaveAttribute("data-tone", "result");
        expect(
            screen.getByText("Try searching every category or add a new product with this name."),
        ).toBeInTheDocument();

        fireEvent.click(screen.getByRole("button", { name: "Clear filters" }));
        fireEvent.click(screen.getByRole("button", { name: "New product “insulin”" }));
        expect(clear).toHaveBeenCalledTimes(1);
        expect(create).toHaveBeenCalledTimes(1);
    });

    it("uses the page tone for a real empty state and the result tone for a filter", () => {
        const cases: Array<[CatalogEmptyProps["kind"], "page" | "result"]> = [
            ["no-category", "page"],
            ["products", "page"],
            ["categories", "page"],
            ["filtered-products", "result"],
            ["filtered-categories", "result"],
        ];
        for (const [kind, tone] of cases) {
            const view = mount({ kind, search: "term" });
            const region = view.container.querySelector("[data-tone]");
            expect(region, `${kind} rendered no empty state`).not.toBeNull();
            expect(region).toHaveAttribute("data-tone", tone);
            view.unmount();
        }
    });

    it("does not render a button when there is no action", () => {
        mount({ kind: "categories" });
        expect(screen.queryByRole("button")).toBeNull();
    });
});
