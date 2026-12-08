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

    it("keeps the hints out of the page and opens them in a popover on hover, focus or click", () => {
        render(
            <ListEmptyState
                tone="welcome"
                icon={null}
                title="Nothing here yet"
                description="Items show up here as they arrive."
                hintsTitle="How to read it"
                hintsLabel="More information"
                hints={[
                    { term: "First", description: "The first meaning." },
                    { term: "Second", description: "The second meaning." },
                ]}
            />,
        );

        expect(screen.queryByRole("term")).not.toBeInTheDocument();
        const trigger = screen.getByRole("button", { name: "More information" });
        expect(trigger).toHaveAttribute("aria-expanded", "false");

        fireEvent.mouseEnter(trigger);
        const popover = screen.getByRole("dialog", { name: "How to read it" });
        expect(trigger).toHaveAttribute("aria-expanded", "true");
        expect(within(popover).getAllByRole("term").map((term) => term.textContent)).toEqual([
            "First",
            "Second",
        ]);
        expect(within(popover).getAllByRole("definition").map((item) => item.textContent)).toEqual([
            "The first meaning.",
            "The second meaning.",
        ]);

        fireEvent.keyDown(document, { key: "Escape" });
        expect(screen.queryByRole("dialog")).not.toBeInTheDocument();

        fireEvent.focus(trigger);
        expect(screen.getByRole("dialog")).toBeInTheDocument();
        fireEvent.blur(trigger);
        expect(screen.queryByRole("dialog")).not.toBeInTheDocument();

        fireEvent.click(trigger);
        fireEvent.mouseLeave(trigger);
        expect(screen.getByRole("dialog")).toBeInTheDocument();
        fireEvent.click(trigger);
        expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });

    it("shows no info button without hints", () => {
        render(<ListEmptyState tone="welcome" icon={null} title="T" description="D" />);
        expect(screen.queryByRole("button")).not.toBeInTheDocument();
    });
});

describe("ListEmptyState page tone", () => {
    const options = (onSelect?: () => void) => [
        { id: "a", icon: <svg data-testid="icon-a" />, name: "Alpha", description: "First option", onSelect },
        { id: "b", icon: null, name: "Beta", description: "Second option" },
    ];
    const steps = [
        { id: "one", title: "Pick", description: "Choose one" },
        { id: "two", title: "Connect" },
    ];

    it("renders a prominent primary action, flat options and numbered steps", () => {
        const select = vi.fn();
        const start = vi.fn();
        render(
            <ListEmptyState
                tone="page"
                icon={null}
                title="Connect your first channel"
                description="Where customers talk to you."
                action={{ label: "Connect", onClick: start }}
                optionsTitle="Pick where to start"
                options={options(select)}
                stepsTitle="How it works"
                steps={steps}
            />,
        );

        expect(screen.getByRole("region", { name: "Connect your first channel" })).toHaveAttribute(
            "data-tone",
            "page",
        );
        expect(screen.getByRole("heading", { level: 3, name: "Pick where to start" })).toBeInTheDocument();
        expect(screen.getByRole("heading", { level: 3, name: "How it works" })).toBeInTheDocument();

        const list = screen.getByRole("list", { name: "Pick where to start" });
        expect(within(list).getAllByRole("listitem")).toHaveLength(2);
        const rowButton = within(list).getByRole("button", { name: /Alpha/ });
        fireEvent.click(rowButton);
        expect(select).toHaveBeenCalledTimes(1);

        const ordered = screen.getByRole("list", { name: "How it works" });
        expect(ordered.tagName).toBe("OL");
        expect(within(ordered).getAllByRole("listitem").map((item) => item.textContent)).toEqual([
            "1PickChoose one",
            "2Connect",
        ]);

        fireEvent.click(screen.getByRole("button", { name: "Connect" }));
        expect(start).toHaveBeenCalledTimes(1);
    });

    it("keeps a row without a handler informative: no button and no chevron", () => {
        render(
            <ListEmptyState
                tone="page"
                icon={null}
                title="Title"
                description="Description"
                optionsTitle="Options"
                options={options(undefined)}
            />,
        );

        expect(screen.queryByRole("button")).toBeNull();
        expect(screen.getByText("Alpha")).toBeInTheDocument();
        expect(document.querySelector(".poph-list-empty__option-chevron")).toBeNull();
    });

    it("puts the note inside the polite status region and orders the primary action before the list", () => {
        render(
            <ListEmptyState
                tone="page"
                icon={null}
                title="Title"
                description="Description"
                note="Ask an administrator."
                optionsTitle="Options"
                options={options(() => undefined)}
                action={{ label: "Go", onClick: () => undefined }}
            />,
        );

        expect(within(screen.getByRole("status")).getByText("Ask an administrator.")).toBeInTheDocument();
        const buttons = screen.getAllByRole("button");
        expect(buttons[0]).toHaveTextContent("Go");
        expect(buttons[1]).toHaveTextContent("Alpha");
    });
});
