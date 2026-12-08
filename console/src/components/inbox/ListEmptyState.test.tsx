import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { ListEmptyState } from "./ListEmptyState";

afterEach(() => {
    cleanup();
});

describe("ListEmptyState", () => {
    it("announces the title and description in a polite status region", () => {
        render(
            <ListEmptyState
                tone="welcome"
                icon={<svg data-testid="icon" />}
                title="Nothing here yet"
                description="Items show up here as they arrive."
            />,
        );

        const status = screen.getByRole("status");
        expect(status).toHaveAttribute("aria-live", "polite");
        expect(within(status).getByRole("heading", { level: 2, name: "Nothing here yet" })).toBeInTheDocument();
        expect(within(status).getByText("Items show up here as they arrive.")).toBeInTheDocument();
        expect(screen.getByRole("region", { name: "Nothing here yet" })).toHaveAttribute(
            "data-tone",
            "welcome",
        );
        expect(screen.getByTestId("icon").parentElement).toHaveAttribute("aria-hidden", "true");
    });

    it("keeps the actions outside the status region and calls them", () => {
        const primary = vi.fn();
        const secondary = vi.fn();
        render(
            <ListEmptyState
                tone="welcome"
                icon={null}
                title="Nothing here yet"
                description="Items show up here as they arrive."
                action={{ label: "Start", onClick: primary }}
                secondaryAction={{ label: "Learn more", onClick: secondary }}
            />,
        );

        expect(within(screen.getByRole("status")).queryByRole("button")).toBeNull();
        fireEvent.click(screen.getByRole("button", { name: "Start" }));
        fireEvent.click(screen.getByRole("button", { name: "Learn more" }));
        expect(primary).toHaveBeenCalledTimes(1);
        expect(secondary).toHaveBeenCalledTimes(1);
    });

    it("renders no button when there is no action", () => {
        render(
            <ListEmptyState tone="result" icon={null} title="No results" description="Try another search." />,
        );

        expect(screen.queryByRole("button")).toBeNull();
        expect(screen.getByRole("region", { name: "No results" })).toHaveAttribute("data-tone", "result");
    });

    it("lists the hints as terms and descriptions under their title", () => {
        render(
            <ListEmptyState
                tone="welcome"
                icon={null}
                title="Nothing here yet"
                description="Items show up here as they arrive."
                hintsTitle="How to read it"
                hints={[
                    { term: "First", description: "The first meaning." },
                    { term: "Second", description: "The second meaning." },
                ]}
            />,
        );

        const list = screen.getAllByRole("term")[0]?.closest("dl");
        expect(list).toHaveAccessibleName("How to read it");
        expect(screen.getAllByRole("term").map((term) => term.textContent)).toEqual([
            "First",
            "Second",
        ]);
        expect(screen.getAllByRole("definition").map((item) => item.textContent)).toEqual([
            "The first meaning.",
            "The second meaning.",
        ]);
    });
});
