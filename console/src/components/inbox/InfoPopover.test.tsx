import { useState } from "react";
import { describe, expect, it } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { SofaModal } from "@sofacoding/sofa-ui";
import { InfoPopover } from "./InfoPopover";

const items = [
    { term: "Personal", description: "Only you see it." },
    { term: "Department", description: "The company sees it and a colleague can take over." },
];

function ModalHarness() {
    const [open, setOpen] = useState(true);
    return (
        <>
            <button type="button">Opener</button>
            <SofaModal open={open} onOpenChange={setOpen} title="New conversation" closeLabel="Close">
                <div className="poph-test-modal-body">
                    <InfoPopover label="Explanation about destination" title="Where it lives" items={items} />
                    <input aria-label="Name" />
                    <input aria-label="Phone" />
                </div>
            </SofaModal>
        </>
    );
}

function infoTrigger(): HTMLElement {
    return screen.getByRole("button", { name: "Explanation about destination" });
}

describe("InfoPopover inside a SofaModal", () => {
    it("portals the popover inside the modal layer so it stays above the dialog", async () => {
        const user = userEvent.setup();
        render(<ModalHarness />);
        const modal = screen.getByRole("dialog", { name: "New conversation" });
        await waitFor(() => expect(screen.getByRole("button", { name: "Close" })).toHaveFocus());
        const trigger = infoTrigger();
        await user.click(trigger);

        const popover = screen.getByRole("dialog", { name: "Where it lives" });
        expect(modal.contains(popover)).toBe(true);
        expect(popover.closest(".sofa-modal")).not.toBeNull();
        expect(popover.closest('[aria-hidden="true"]')).toBeNull();
        expect(trigger).toHaveAttribute("aria-expanded", "true");
        expect(trigger).toHaveAttribute("aria-controls", popover.id);
        expect(within(popover).getByText("Only you see it.")).toBeInTheDocument();
    });

    it("closes on Escape before the modal and returns focus to the trigger", async () => {
        const user = userEvent.setup();
        render(<ModalHarness />);
        await waitFor(() => expect(screen.getByRole("button", { name: "Close" })).toHaveFocus());
        const trigger = infoTrigger();
        await user.click(trigger);
        const popover = screen.getByRole("dialog", { name: "Where it lives" });
        expect(popover).toBeInTheDocument();

        await user.keyboard("{Escape}");

        expect(screen.queryByRole("dialog", { name: "Where it lives" })).not.toBeInTheDocument();
        expect(screen.getByRole("dialog", { name: "New conversation" })).toBeInTheDocument();
        await waitFor(() => expect(trigger).toHaveFocus());

        await user.keyboard("{Escape}");

        await waitFor(() => {
            expect(screen.queryByRole("dialog", { name: "New conversation" })).not.toBeInTheDocument();
        });
    });

    it("keeps the modal open when the pointer lands inside the popover", async () => {
        const user = userEvent.setup();
        render(<ModalHarness />);
        await waitFor(() => expect(screen.getByRole("button", { name: "Close" })).toHaveFocus());
        const trigger = infoTrigger();
        await user.click(trigger);
        const popover = screen.getByRole("dialog", { name: "Where it lives" });

        fireEvent.pointerDown(popover);
        fireEvent.mouseDown(popover);
        fireEvent.click(popover);

        expect(screen.getByRole("dialog", { name: "New conversation" })).toBeInTheDocument();
        expect(screen.getByRole("dialog", { name: "Where it lives" })).toBeInTheDocument();
    });

    it("does not trap focus: Tab leaves the trigger for the next field and closes the popover", async () => {
        const user = userEvent.setup();
        render(<ModalHarness />);
        await waitFor(() => expect(screen.getByRole("button", { name: "Close" })).toHaveFocus());
        const trigger = infoTrigger();
        await user.click(trigger);
        expect(screen.getByRole("dialog", { name: "Where it lives" })).toBeInTheDocument();

        await user.tab();

        const nameInput = screen.getByRole("textbox", { name: "Name" });
        expect(nameInput).toHaveFocus();
        expect(screen.queryByRole("dialog", { name: "Where it lives" })).not.toBeInTheDocument();
    });
});

describe("InfoPopover outside a modal", () => {
    it("keeps its body portal and pointer, focus and click opening behavior", async () => {
        const user = userEvent.setup();
        const { container } = render(
            <div>
                <InfoPopover label="More information" title="Hints" items={items} />
                <button type="button">Next</button>
            </div>,
        );
        const trigger = screen.getByRole("button", { name: "More information" });
        await user.click(trigger);
        const popover = screen.getByRole("dialog", { name: "Hints" });
        expect(container.contains(popover)).toBe(false);
        expect(popover.parentElement).toBe(document.body);

        await user.keyboard("{Escape}");
        expect(screen.queryByRole("dialog", { name: "Hints" })).not.toBeInTheDocument();
        expect(trigger).toHaveFocus();

        fireEvent.mouseEnter(trigger);
        expect(screen.getByRole("dialog", { name: "Hints" })).toBeInTheDocument();
        fireEvent.mouseLeave(trigger);
        await waitFor(() => {
            expect(screen.queryByRole("dialog", { name: "Hints" })).not.toBeInTheDocument();
        });
    });
});
