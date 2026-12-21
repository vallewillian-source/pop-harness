import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createTranslator } from "../i18n";
import { StopServerDialog } from "./StopServerDialog";

const t = createTranslator("en-US");
const pt = createTranslator("pt-BR");

afterEach(() => {
    cleanup();
});

function renderDialog(overrides: Partial<Parameters<typeof StopServerDialog>[0]> = {}) {
    const onCancel = vi.fn();
    const onConfirm = vi.fn();
    render(
        <StopServerDialog
            t={t}
            busy={false}
            failed={false}
            onCancel={onCancel}
            onConfirm={onConfirm}
            {...overrides}
        />,
    );
    return { onCancel, onConfirm };
}

describe("StopServerDialog", () => {
    it("renders the title, body, Cancel and Stop with Stop focused", () => {
        renderDialog();
        const dialog = screen.getByRole("dialog", { name: t("stopDialog.title") });
        expect(dialog.getAttribute("aria-modal")).toBe("true");
        expect(within(dialog).getByText(t("stopDialog.body"))).not.toBeNull();
        expect(within(dialog).getByRole("button", { name: t("stopDialog.cancel") })).not.toBeNull();
        const confirm = within(dialog).getByRole("button", { name: t("stopDialog.confirm") });
        expect(document.activeElement).toBe(confirm);
    });

    it("renders Portuguese copy", () => {
        renderDialog({ t: pt });
        expect(screen.getByRole("dialog", { name: pt("stopDialog.title") })).not.toBeNull();
        expect(screen.getByText(pt("stopDialog.body"))).not.toBeNull();
        expect(screen.getByRole("button", { name: pt("stopDialog.confirm") })).not.toBeNull();
    });

    it("calls onCancel and onConfirm from the buttons", () => {
        const { onCancel, onConfirm } = renderDialog();
        fireEvent.click(screen.getByRole("button", { name: t("stopDialog.cancel") }));
        expect(onCancel).toHaveBeenCalledTimes(1);
        fireEvent.click(screen.getByRole("button", { name: t("stopDialog.confirm") }));
        expect(onConfirm).toHaveBeenCalledTimes(1);
    });

    it("cancels on Escape unless busy", () => {
        const { onCancel } = renderDialog();
        fireEvent.keyDown(document, { key: "Escape" });
        expect(onCancel).toHaveBeenCalledTimes(1);
        cleanup();

        const busy = renderDialog({ busy: true });
        fireEvent.keyDown(document, { key: "Escape" });
        expect(busy.onCancel).not.toHaveBeenCalled();
    });

    it("cancels on backdrop press and ignores presses inside the dialog", () => {
        const { onCancel } = renderDialog();
        const dialog = screen.getByRole("dialog");
        fireEvent.mouseDown(dialog);
        expect(onCancel).not.toHaveBeenCalled();
        fireEvent.mouseDown(dialog.parentElement as HTMLElement);
        expect(onCancel).toHaveBeenCalledTimes(1);
    });

    it("ignores backdrop presses while busy", () => {
        const { onCancel } = renderDialog({ busy: true });
        const dialog = screen.getByRole("dialog");
        fireEvent.mouseDown(dialog.parentElement as HTMLElement);
        expect(onCancel).not.toHaveBeenCalled();
    });

    it("disables both buttons while busy", () => {
        renderDialog({ busy: true });
        expect((screen.getByRole("button", { name: t("stopDialog.cancel") }) as HTMLButtonElement).disabled).toBe(true);
        expect((screen.getByRole("button", { name: t("stopDialog.confirm") }) as HTMLButtonElement).disabled).toBe(true);
    });

    it("shows the action error when failed", () => {
        renderDialog({ failed: true });
        expect(screen.getByRole("alert").textContent).toBe(t("common.actionFailed"));
    });

    it("traps focus in both directions", () => {
        renderDialog();
        const cancel = screen.getByRole("button", { name: t("stopDialog.cancel") });
        const confirm = screen.getByRole("button", { name: t("stopDialog.confirm") });
        expect(document.activeElement).toBe(confirm);
        fireEvent.keyDown(confirm, { key: "Tab" });
        expect(document.activeElement).toBe(cancel);
        fireEvent.keyDown(cancel, { key: "Tab", shiftKey: true });
        expect(document.activeElement).toBe(confirm);
        fireEvent.keyDown(cancel, { key: "Tab" });
        expect(document.activeElement).toBe(cancel);
        fireEvent.keyDown(confirm, { key: "Tab", shiftKey: true });
        expect(document.activeElement).toBe(confirm);
    });

    it("restores focus to the return target on close", () => {
        const button = document.createElement("button");
        document.body.appendChild(button);
        button.focus();
        const ref = { current: button };
        const { unmount } = (() => {
            render(
                <StopServerDialog
                    t={t}
                    busy={false}
                    failed={false}
                    onCancel={vi.fn()}
                    onConfirm={vi.fn()}
                    returnFocusRef={ref}
                />,
            );
            return { unmount: cleanup };
        })();
        expect(document.activeElement).not.toBe(button);
        unmount();
        expect(document.activeElement).toBe(button);
        button.remove();
    });
});
