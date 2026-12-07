import type { ComponentType } from "react";
import { describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, useLocation } from "react-router-dom";
import { AssistantAddCard, AssistantEmpty } from "./AssistantEmpty";

const ORG = "org_1";
const AGENTS_PATH = `/orgs/${ORG}/agents`;

type Tile = {
    label: string;
    title: string;
    Component: ComponentType<{ orgId: string }>;
};

const TILES: Tile[] = [
    { label: "AssistantAddCard", title: "Add assistant", Component: AssistantAddCard },
    { label: "AssistantEmpty", title: "No assistants yet", Component: AssistantEmpty },
];

function LocationProbe() {
    const location = useLocation();
    return <span data-testid="path">{location.pathname}</span>;
}

function renderTile(Component: Tile["Component"]) {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}`]}>
            <Component orgId={ORG} />
            <LocationProbe />
        </MemoryRouter>,
    );
}

describe.each(TILES)("$label", ({ title, Component }) => {
    it("renders one real button with the title in its accessible name and no nested button", () => {
        renderTile(Component);

        const button = screen.getByRole("button", { name: new RegExp(title) });

        expect(button.tagName).toBe("BUTTON");
        expect(button).toHaveAttribute("type", "button");
        expect(document.querySelectorAll("button")).toHaveLength(1);
        expect(button.querySelectorAll("button")).toHaveLength(0);
        expect(document.querySelectorAll("button button")).toHaveLength(0);
    });

    it("navigates to the agents screen when the tile itself is clicked", async () => {
        const user = userEvent.setup();
        renderTile(Component);

        expect(screen.getByTestId("path")).toHaveTextContent(`/orgs/${ORG}`);
        await user.click(screen.getByText(title));

        expect(screen.getByTestId("path")).toHaveTextContent(AGENTS_PATH);
    });

    it("navigates to the agents screen when the pill is clicked", async () => {
        const user = userEvent.setup();
        renderTile(Component);

        await user.click(screen.getByRole("button", { name: new RegExp(title) }));

        expect(screen.getByTestId("path")).toHaveTextContent(AGENTS_PATH);
    });

    it("is reachable with Tab and activates with Enter", async () => {
        const user = userEvent.setup();
        renderTile(Component);

        const button = screen.getByRole("button", { name: new RegExp(title) });
        await user.tab();

        expect(button).toHaveFocus();
        await user.keyboard("{Enter}");

        expect(screen.getByTestId("path")).toHaveTextContent(AGENTS_PATH);
    });

    it("activates with Space", async () => {
        const user = userEvent.setup();
        renderTile(Component);

        await user.tab();
        expect(screen.getByRole("button", { name: new RegExp(title) })).toHaveFocus();
        await user.keyboard(" ");

        expect(screen.getByTestId("path")).toHaveTextContent(AGENTS_PATH);
    });
});
