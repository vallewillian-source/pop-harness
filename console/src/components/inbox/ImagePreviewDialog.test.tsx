import { useRef, useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ImagePreviewDialog } from "./ImagePreviewDialog";

afterEach(() => {
    document.body.style.overflow = "";
});

function Harness({
    name = "photo.png",
    src = "blob:preview-1",
    onClosed,
}: {
    name?: string;
    src?: string;
    onClosed?: () => void;
}) {
    const [open, setOpen] = useState(false);
    const triggerRef = useRef<HTMLButtonElement | null>(null);
    return (
        <>
            <button ref={triggerRef} type="button" onClick={() => setOpen(true)}>
                Open {name}
            </button>
            <button type="button">Background action</button>
            <ImagePreviewDialog
                open={open}
                src={src}
                alt={name}
                name={name}
                triggerRef={triggerRef}
                onClose={() => {
                    setOpen(false);
                    onClosed?.();
                }}
            />
        </>
    );
}

describe("image preview dialog", () => {
    it("renders nothing until opened, then shows an accessible dialog with the same source", async () => {
        const openSpy = vi.spyOn(window, "open").mockImplementation(() => null);
        render(<Harness />);
        expect(screen.queryByRole("dialog")).toBeNull();

        await userEvent.setup().click(screen.getByRole("button", { name: "Open photo.png" }));

        const dialog = screen.getByRole("dialog", { name: "Image preview: photo.png" });
        expect(dialog).toHaveAttribute("aria-modal", "true");
        const image = within(dialog).getByRole("img", { name: "photo.png" });
        expect(image).toHaveAttribute("src", "blob:preview-1");
        expect(image).toHaveAttribute("alt", "photo.png");
        expect(within(dialog).getByRole("heading", { name: "photo.png" })).toBeInTheDocument();
        const close = within(dialog).getByRole("button", { name: "Close image photo.png" });
        expect(close).toHaveFocus();
        expect(document.body.style.overflow).toBe("hidden");
        expect(document.querySelector('a[target="_blank"]')).toBeNull();
        expect(openSpy).not.toHaveBeenCalled();
    });

    it("closes on the close button, Escape and the backdrop, but not on the image or header", async () => {
        const onClosed = vi.fn();
        render(<Harness onClosed={onClosed} />);
        const user = userEvent.setup();
        const trigger = screen.getByRole("button", { name: "Open photo.png" });

        await user.click(trigger);
        let dialog = screen.getByRole("dialog", { name: "Image preview: photo.png" });
        const close = within(dialog).getByRole("button", { name: "Close image photo.png" });
        await user.click(within(dialog).getByRole("img", { name: "photo.png" }));
        expect(screen.getByRole("dialog")).toBeInTheDocument();
        expect(close).toHaveFocus();
        await user.click(within(dialog).getByRole("heading", { name: "photo.png" }));
        expect(screen.getByRole("dialog")).toBeInTheDocument();
        expect(close).toHaveFocus();
        fireEvent.click(document.querySelector(".poph-image-preview__header") as HTMLElement);
        expect(screen.getByRole("dialog")).toBeInTheDocument();

        await user.click(close);
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(onClosed).toHaveBeenCalledTimes(1);
        await waitFor(() => expect(trigger).toHaveFocus());
        expect(document.body.style.overflow).toBe("");

        await user.click(trigger);
        dialog = screen.getByRole("dialog", { name: "Image preview: photo.png" });
        await user.keyboard("{Escape}");
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(onClosed).toHaveBeenCalledTimes(2);
        await waitFor(() => expect(trigger).toHaveFocus());

        await user.click(trigger);
        fireEvent.click(document.querySelector(".poph-image-preview") as HTMLElement);
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(onClosed).toHaveBeenCalledTimes(3);
        await waitFor(() => expect(trigger).toHaveFocus());
    });

    it("traps Tab inside the dialog and returns focus to the trigger", async () => {
        render(<Harness />);
        const user = userEvent.setup();
        const trigger = screen.getByRole("button", { name: "Open photo.png" });
        await user.click(trigger);
        const dialog = screen.getByRole("dialog", { name: "Image preview: photo.png" });
        const close = within(dialog).getByRole("button", { name: "Close image photo.png" });
        expect(close).toHaveFocus();

        await user.tab();
        expect(close).toHaveFocus();
        await user.tab({ shift: true });
        expect(close).toHaveFocus();

        screen.getByRole("button", { name: "Background action" }).focus();
        fireEvent.keyDown(document, { key: "Tab" });
        expect(close).toHaveFocus();
        screen.getByRole("button", { name: "Background action" }).focus();
        fireEvent.keyDown(document, { key: "Tab", shiftKey: true });
        expect(close).toHaveFocus();

        await user.keyboard("{Escape}");
        expect(screen.queryByRole("dialog")).toBeNull();
        await waitFor(() => expect(trigger).toHaveFocus());
    });

    it("locks the body scroll and restores the previous value on close and unmount", async () => {
        document.body.style.overflow = "scroll";
        const view = render(<Harness />);
        const user = userEvent.setup();
        const trigger = screen.getByRole("button", { name: "Open photo.png" });

        await user.click(trigger);
        expect(document.body.style.overflow).toBe("hidden");
        await user.keyboard("{Escape}");
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(document.body.style.overflow).toBe("scroll");

        await user.click(trigger);
        expect(screen.getByRole("dialog")).toBeInTheDocument();
        expect(document.body.style.overflow).toBe("hidden");
        view.unmount();
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(document.body.style.overflow).toBe("scroll");
    });

    it("closes the previous dialog when another one opens", async () => {
        render(
            <>
                <Harness name="one.png" src="blob:preview-1" />
                <Harness name="two.png" src="blob:preview-2" />
            </>,
        );
        const user = userEvent.setup();
        await user.click(screen.getByRole("button", { name: "Open one.png" }));
        expect(screen.getByRole("dialog", { name: "Image preview: one.png" })).toBeInTheDocument();

        fireEvent.click(screen.getByRole("button", { name: "Open two.png" }));
        await waitFor(() =>
            expect(screen.getByRole("dialog", { name: "Image preview: two.png" })).toBeInTheDocument(),
        );
        expect(document.querySelectorAll('[role="dialog"]')).toHaveLength(1);
        expect(screen.queryByRole("dialog", { name: "Image preview: one.png" })).toBeNull();
        expect(document.body.style.overflow).toBe("hidden");
    });
});
