import { afterEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MessageActions } from "./MessageActions";

function setClipboard(writeText: ReturnType<typeof vi.fn>) {
    Object.defineProperty(navigator, "clipboard", {
        configurable: true,
        value: { writeText },
    });
}

afterEach(() => {
    Object.defineProperty(navigator, "clipboard", {
        configurable: true,
        value: undefined,
    });
});
describe("message actions menu", () => {
    it("opens the menu with reply, react and copy in order", async () => {
        const user = userEvent.setup();
        const onReply = vi.fn();
        const onReact = vi.fn();
        render(
            <MessageActions
                side="in"
                canReply
                canReact
                copyText="Hello there"
                onReply={onReply}
                onReact={onReact}
            />,
        );

        const trigger = screen.getByRole("button", { name: "More message actions" });
        expect(trigger).toHaveAttribute("aria-haspopup", "menu");
        expect(trigger).toHaveAttribute("aria-expanded", "false");

        await user.click(trigger);
        expect(trigger).toHaveAttribute("aria-expanded", "true");
        const menu = screen.getByRole("menu", { name: "More message actions" });
        expect(menu).toBeInTheDocument();
        const items = screen.getAllByRole("menuitem");
        expect(items.map((item) => item.textContent)).toEqual(["Reply", "React", "Copy text"]);
        const first = items[0];
        expect(first).toBeDefined();
        if (first === undefined) return;
        await user.click(first);
        expect(onReply).toHaveBeenCalledTimes(1);
        expect(screen.queryByRole("menu")).toBeNull();
        await waitFor(() => expect(trigger).toHaveFocus());
    });

    it("selects React and Copy text from the menu", async () => {
        const user = userEvent.setup();
        const onReact = vi.fn();
        const writeText = vi.fn().mockResolvedValue(undefined);
        setClipboard(writeText);
        const { rerender } = render(
            <MessageActions
                side="in"
                canReply={false}
                canReact
                copyText="Hello there"
                onReact={onReact}
            />,
        );
        const trigger = screen.getByRole("button", { name: "More message actions" });
        await user.click(trigger);
        await user.click(screen.getByRole("menuitem", { name: "React" }));
        expect(onReact).toHaveBeenCalledTimes(1);
        expect(screen.queryByRole("menu")).toBeNull();

        rerender(
            <MessageActions
                side="in"
                canReply={false}
                canReact={false}
                copyText="Hello there"
            />,
        );
        await user.click(trigger);
        await user.click(screen.getByRole("menuitem", { name: "Copy text" }));
        expect(writeText).toHaveBeenCalledWith("Hello there");
        expect(screen.queryByRole("menu")).toBeNull();
        await waitFor(() => expect(trigger).toHaveFocus());
    });

    it("moves with arrows, Home and End, selects with Enter and closes with Escape restoring focus", async () => {
        const user = userEvent.setup();
        const onReply = vi.fn();
        render(
            <MessageActions
                side="in"
                canReply
                canReact
                copyText="Hello there"
                onReply={onReply}
                onReact={vi.fn()}
            />,
        );
        const trigger = screen.getByRole("button", { name: "More message actions" });
        trigger.focus();
        await user.keyboard("{ArrowDown}");
        const items = screen.getAllByRole("menuitem");
        await waitFor(() => expect(items[0]).toHaveFocus());

        await user.keyboard("{ArrowDown}");
        expect(items[1]).toHaveFocus();
        await user.keyboard("{End}");
        expect(items[2]).toHaveFocus();
        await user.keyboard("{Home}");
        expect(items[0]).toHaveFocus();
        await user.keyboard("{ArrowUp}");
        expect(items[2]).toHaveFocus();
        await user.keyboard("{ArrowDown}");
        expect(items[0]).toHaveFocus();
        await user.keyboard("{Enter}");
        expect(onReply).toHaveBeenCalledTimes(1);
        await waitFor(() => expect(trigger).toHaveFocus());

        await user.keyboard("{ArrowUp}");
        await waitFor(() => expect(screen.getAllByRole("menuitem")[2]).toHaveFocus());
        await user.keyboard("{Escape}");
        expect(screen.queryByRole("menu")).toBeNull();
        await waitFor(() => expect(trigger).toHaveFocus());
    });

    it("closes on an outside pointer press", async () => {
        const user = userEvent.setup();
        render(
            <MessageActions
                side="agent"
                canReply={false}
                canReact
                copyText="Hello there"
                onReact={vi.fn()}
            />,
        );
        const trigger = screen.getByRole("button", { name: "More message actions" });
        await user.click(trigger);
        expect(screen.getByRole("menu")).toBeInTheDocument();
        fireEvent.pointerDown(document.body);
        await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    });

    it("hides Reply without a reply callback or permission", async () => {
        const user = userEvent.setup();
        const { rerender } = render(
            <MessageActions
                side="in"
                canReply={false}
                canReact
                copyText="Hello"
                onReply={vi.fn()}
                onReact={vi.fn()}
            />,
        );
        const trigger = screen.getByRole("button", { name: "More message actions" });
        await user.click(trigger);
        expect(screen.queryByRole("menuitem", { name: "Reply" })).toBeNull();
        expect(screen.getByRole("menuitem", { name: "React" })).toBeInTheDocument();
        expect(screen.getByRole("menuitem", { name: "Copy text" })).toBeInTheDocument();
        fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });

        rerender(
            <MessageActions side="in" canReply canReact copyText="Hello" onReact={vi.fn()} />,
        );
        await user.click(trigger);
        expect(screen.queryByRole("menuitem", { name: "Reply" })).toBeNull();
    });

    it("renders nothing without actions", () => {
        const { container } = render(
            <MessageActions side="in" canReply={false} canReact={false} copyText="   " />,
        );
        expect(container.firstChild).toBeNull();
        expect(screen.queryByRole("button")).toBeNull();
    });

});
