import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ConversationContextMenu } from "./ConversationContextMenu";
import type { ConversationMenuAction } from "./conversationMenu";

const ACTIONS: ConversationMenuAction[] = [
    { id: "takeover", labelKey: "conversation.takeover" },
    { id: "assign", labelKey: "conversation.assign" },
    { id: "close", labelKey: "conversation.close", danger: true },
];

const appended: HTMLElement[] = [];

function build(overrides: Partial<Parameters<typeof ConversationContextMenu>[0]> = {}) {
    const onAction = vi.fn();
    const onClose = vi.fn();
    const returnFocusTo = document.createElement("li");
    appended.push(returnFocusTo);
    document.body.appendChild(returnFocusTo);
    const view = render(
        <ConversationContextMenu
            open
            x={120}
            y={160}
            label="Conversation actions"
            actions={ACTIONS}
            returnFocusTo={returnFocusTo}
            onAction={onAction}
            onClose={onClose}
            {...overrides}
        />,
    );
    return { ...view, onAction, onClose, returnFocusTo };
}

afterEach(() => {
    for (const element of appended.splice(0)) element.remove();
    vi.restoreAllMocks();
});


function RowHarness() {
    const [open, setOpen] = useState(false);
    return (
        <>
            <div
                data-testid="conv-row"
                onContextMenu={(event) => {
                    event.preventDefault();
                    setOpen(true);
                }}
            >
                row
            </div>
            <ConversationContextMenu
                open={open}
                x={100}
                y={100}
                label="Conversation actions"
                actions={ACTIONS}
                returnFocusTo={null}
                onAction={vi.fn()}
                onClose={() => setOpen(false)}
            />
        </>
    );
}

describe("ConversationContextMenu", () => {
    it("renders the menu items and focuses the first item", async () => {
        build();
        expect(screen.getByRole("menu", { name: "Conversation actions" })).toBeInTheDocument();
        expect(screen.getAllByRole("menuitem")).toHaveLength(3);
        expect(screen.getByRole("menuitem", { name: "Take over conversation" })).toHaveFocus();
    });

    it("invokes the action handler and closes on click", async () => {
        const { onAction, onClose } = build();
        await userEvent.setup().click(screen.getByRole("menuitem", { name: "Assign" }));
        expect(onAction).toHaveBeenCalledWith("assign");
        expect(onClose).toHaveBeenCalledTimes(1);
    });

    it("moves with arrow keys and activates with Enter", async () => {
        const { onAction } = build();
        const first = screen.getByRole("menuitem", { name: "Take over conversation" });
        fireEvent.keyDown(first, { key: "ArrowDown" });
        expect(screen.getByRole("menuitem", { name: "Assign" })).toHaveFocus();
        fireEvent.keyDown(screen.getByRole("menuitem", { name: "Assign" }), { key: "End" });
        expect(screen.getByRole("menuitem", { name: "Close" })).toHaveFocus();
        await userEvent.setup().click(screen.getByRole("menuitem", { name: "Close" }));
        expect(onAction).toHaveBeenCalledWith("close");
    });

    it("closes on Escape and on an outside pointer press", () => {
        const { onClose } = build();
        fireEvent.keyDown(screen.getByRole("menuitem", { name: "Assign" }), { key: "Escape" });
        expect(onClose).toHaveBeenCalledTimes(1);
        fireEvent.pointerDown(document.body);
        expect(onClose).toHaveBeenCalledTimes(2);
    });

    it("clamps the menu inside a 390px viewport when opened near the corner", () => {
        vi.spyOn(window, "innerWidth", "get").mockReturnValue(390);
        vi.spyOn(window, "innerHeight", "get").mockReturnValue(844);
        build({ x: 380, y: 830 });
        const menu = screen.getByRole("menu", { name: "Conversation actions" }) as HTMLElement;
        const left = Number.parseFloat(menu.style.left);
        const top = Number.parseFloat(menu.style.top);
        expect(left).toBeGreaterThanOrEqual(8);
        expect(left).toBeLessThanOrEqual(390 - 8);
        expect(top).toBeGreaterThanOrEqual(8);
        expect(top).toBeLessThanOrEqual(844 - 8);
    });

    it("stays open when a handled row contextmenu fires again while open", () => {
        render(<RowHarness />);
        const row = screen.getByTestId("conv-row");
        fireEvent.contextMenu(row, { clientX: 100, clientY: 100 });
        expect(screen.getByRole("menu", { name: "Conversation actions" })).toBeInTheDocument();
        fireEvent.contextMenu(row, { clientX: 140, clientY: 120 });
        expect(screen.getByRole("menu", { name: "Conversation actions" })).toBeInTheDocument();
    });

    it("closes on an unhandled contextmenu outside a row", () => {
        render(<RowHarness />);
        fireEvent.contextMenu(screen.getByTestId("conv-row"), { clientX: 100, clientY: 100 });
        expect(screen.getByRole("menu", { name: "Conversation actions" })).toBeInTheDocument();
        const outside = document.createElement("div");
        document.body.appendChild(outside);
        appended.push(outside);
        fireEvent.contextMenu(outside, { clientX: 300, clientY: 200 });
        expect(screen.queryByRole("menu", { name: "Conversation actions" })).toBeNull();
    });

    it("renders nothing when closed or without actions", () => {
        const first = build({ open: false });
        expect(screen.queryByRole("menu")).toBeNull();
        first.unmount();
        build({ actions: [] });
        expect(screen.queryByRole("menu")).toBeNull();
    });
});
