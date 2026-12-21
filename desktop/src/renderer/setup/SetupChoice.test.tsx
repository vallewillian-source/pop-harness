import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { createTranslator } from "../i18n";
import { SetupChoice } from "./SetupChoice";
import { installBridge, PRODUCT } from "./test-support";

const t = createTranslator("en-US");
const pt = createTranslator("pt-BR");

afterEach(() => {
    cleanup();
    delete window.desktop;
});

describe("SetupChoice", () => {
    it("renders both options with the local option recommended and selected", () => {
        installBridge();
        render(<SetupChoice t={t} productName={PRODUCT} initialOption="local" canCancel={false} />);
        expect(screen.getByRole("heading", { level: 1, name: t("welcome.title", { product: PRODUCT }) })).not.toBeNull();
        expect(screen.getByText(t("welcome.subtitle", { product: PRODUCT }))).not.toBeNull();
        const local = screen.getByRole("radio", { name: new RegExp(t("welcome.local.title")) });
        const remote = screen.getByRole("radio", { name: new RegExp(t("welcome.remote.title")) });
        expect(local.getAttribute("aria-checked")).toBe("true");
        expect(remote.getAttribute("aria-checked")).toBe("false");
        expect(screen.getByText(t("setup.recommended"))).not.toBeNull();
        expect(screen.getByText(t("welcome.hint"))).not.toBeNull();
        expect(screen.getByText(t("welcome.local.body", { product: PRODUCT }))).not.toBeNull();
        expect(screen.getByText(t("welcome.remote.body", { product: PRODUCT }))).not.toBeNull();
        expect(screen.queryByRole("button", { name: t("setup.back") })).toBeNull();
        expect(document.activeElement).toBe(local);
    });

    it("continues with the local choice", async () => {
        const mocks = installBridge();
        render(<SetupChoice t={t} productName={PRODUCT} initialOption="local" canCancel={false} />);
        fireEvent.click(screen.getByRole("button", { name: t("setup.continue") }));
        await waitFor(() => {
            expect(mocks.choose).toHaveBeenCalledWith("local");
        });
    });

    it("selects the remote option and continues with remote", async () => {
        const mocks = installBridge();
        render(<SetupChoice t={t} productName={PRODUCT} initialOption="local" canCancel={false} />);
        const remote = screen.getByRole("radio", { name: new RegExp(t("welcome.remote.title")) });
        fireEvent.click(remote);
        expect(remote.getAttribute("aria-checked")).toBe("true");
        fireEvent.click(screen.getByRole("button", { name: t("setup.continue") }));
        await waitFor(() => {
            expect(mocks.choose).toHaveBeenCalledWith("remote");
        });
    });

    it("moves the selection with the arrow keys and roving focus", () => {
        installBridge();
        render(<SetupChoice t={t} productName={PRODUCT} initialOption="local" canCancel={false} />);
        const local = screen.getByRole("radio", { name: new RegExp(t("welcome.local.title")) });
        const remote = screen.getByRole("radio", { name: new RegExp(t("welcome.remote.title")) });
        fireEvent.keyDown(local, { key: "ArrowDown" });
        expect(remote.getAttribute("aria-checked")).toBe("true");
        expect(remote.getAttribute("tabindex")).toBe("0");
        expect(local.getAttribute("tabindex")).toBe("-1");
        expect(document.activeElement).toBe(remote);
        fireEvent.keyDown(remote, { key: "ArrowUp" });
        expect(local.getAttribute("aria-checked")).toBe("true");
    });

    it("prefills the remote option when the saved server is remote", () => {
        installBridge();
        render(<SetupChoice t={t} productName={PRODUCT} initialOption="remote" canCancel />);
        const remote = screen.getByRole("radio", { name: new RegExp(t("welcome.remote.title")) });
        expect(remote.getAttribute("aria-checked")).toBe("true");
        expect(screen.getByRole("button", { name: t("setup.back") })).not.toBeNull();
    });

    it("cancels back through the button and Escape when canCancel is true", async () => {
        const mocks = installBridge();
        render(<SetupChoice t={t} productName={PRODUCT} initialOption="local" canCancel />);
        const backButton = screen.getByRole("button", { name: t("setup.back") }) as HTMLButtonElement;
        fireEvent.click(backButton);
        await waitFor(() => {
            expect(mocks.cancel).toHaveBeenCalledWith("back");
            expect(backButton.disabled).toBe(false);
        });
        fireEvent.keyDown(document, { key: "Escape" });
        await waitFor(() => {
            expect(mocks.cancel).toHaveBeenCalledTimes(2);
        });
    });

    it("ignores Escape when canCancel is false", () => {
        const mocks = installBridge();
        render(<SetupChoice t={t} productName={PRODUCT} initialOption="local" canCancel={false} />);
        fireEvent.keyDown(document, { key: "Escape" });
        expect(mocks.cancel).not.toHaveBeenCalled();
    });

    it("disables the actions while choosing and shows the failure on rejection", async () => {
        const mocks = installBridge();
        let rejectChoose!: (error: Error) => void;
        mocks.choose.mockImplementationOnce(
            () =>
                new Promise<void>((_resolve, reject) => {
                    rejectChoose = reject;
                }),
        );
        render(<SetupChoice t={t} productName={PRODUCT} initialOption="local" canCancel={false} />);
        const continueButton = screen.getByRole("button", { name: t("setup.continue") }) as HTMLButtonElement;
        fireEvent.click(continueButton);
        expect(continueButton.disabled).toBe(true);
        await act(async () => {
            rejectChoose(new Error("ipc failed"));
        });
        await screen.findByText(t("common.actionFailed"));
        expect(continueButton.disabled).toBe(false);
    });

    it("renders Portuguese copy", () => {
        installBridge();
        render(<SetupChoice t={pt} productName={PRODUCT} initialOption="local" canCancel={false} />);
        expect(screen.getByRole("heading", { level: 1, name: pt("welcome.title", { product: PRODUCT }) })).not.toBeNull();
        expect(screen.getByText(pt("setup.recommended"))).not.toBeNull();
        expect(screen.getByRole("button", { name: pt("setup.continue") })).not.toBeNull();
    });
});
