import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { createTranslator } from "../../i18n";
import { DoneStep } from "./DoneStep";
import { installBridge, PRODUCT } from "../test-support";

const t = createTranslator("en-US");
const pt = createTranslator("pt-BR");

afterEach(() => {
    cleanup();
    delete window.desktop;
});

function renderStep(
    overrides: Partial<Parameters<typeof DoneStep>[0]> = {},
    mocks = installBridge(),
) {
    const props: Parameters<typeof DoneStep>[0] = {
        t,
        productName: PRODUCT,
        port: 7480,
        fallbackOrigin: null,
        initialStartAtLogin: true,
        ...overrides,
    };
    render(<DoneStep {...props} />);
    return { props, mocks };
}

describe("DoneStep", () => {
    it("shows the running address, the status and the default-on checkbox", () => {
        renderStep();
        expect(
            screen.getByRole("heading", { level: 1, name: t("done.title") }),
        ).not.toBeNull();
        expect(screen.getByText(t("done.eyebrow"))).not.toBeNull();
        expect(screen.getByText(t("done.subtitle"))).not.toBeNull();
        expect(screen.getByText(t("done.addressLabel"))).not.toBeNull();
        expect(screen.getByText("http://127.0.0.1:7480")).not.toBeNull();
        expect(screen.getByText(t("done.running"))).not.toBeNull();
        const checkbox = screen.getByRole("checkbox", {
            name: t("done.startAtLogin", { product: PRODUCT }),
        }) as HTMLInputElement;
        expect(checkbox.checked).toBe(true);
        expect(screen.getByRole("button", { name: t("done.openConsole") })).not.toBeNull();
    });

    it("falls back to the local origin when the port is unknown", () => {
        renderStep({ port: null, fallbackOrigin: "http://127.0.0.1:7490" });
        expect(screen.getByText("http://127.0.0.1:7490")).not.toBeNull();
    });

    it("persists start at login as on by default when it was off", async () => {
        const mocks = installBridge();
        renderStep({ initialStartAtLogin: false }, mocks);
        await waitFor(() => {
            expect(mocks.localSettingsSet).toHaveBeenCalledWith({ startAtLogin: true });
        });
    });

    it("does not rewrite the preference when start at login is already on", () => {
        const mocks = installBridge();
        renderStep({ initialStartAtLogin: true }, mocks);
        expect(mocks.localSettingsSet).not.toHaveBeenCalled();
    });

    it("saves the checkbox when toggled and reverts on failure", async () => {
        const mocks = installBridge();
        renderStep({ initialStartAtLogin: true }, mocks);
        const checkbox = screen.getByRole("checkbox") as HTMLInputElement;
        fireEvent.click(checkbox);
        await waitFor(() => {
            expect(mocks.localSettingsSet).toHaveBeenCalledWith({ startAtLogin: false });
        });
        expect(checkbox.checked).toBe(false);
        cleanup();

        const failing = installBridge();
        failing.localSettingsSet.mockResolvedValueOnce({ ok: false, code: "write_failed" });
        renderStep({ initialStartAtLogin: true }, failing);
        const second = screen.getByRole("checkbox") as HTMLInputElement;
        fireEvent.click(second);
        await screen.findByText(t("common.actionFailed"));
        expect(second.checked).toBe(true);
    });

    it("opens the Console through choose(local) and shows failures", async () => {
        const mocks = installBridge();
        renderStep({ initialStartAtLogin: true }, mocks);
        fireEvent.click(screen.getByRole("button", { name: t("done.openConsole") }));
        await waitFor(() => {
            expect(mocks.choose).toHaveBeenCalledWith("local");
        });
        cleanup();

        const failing = installBridge();
        failing.choose.mockRejectedValueOnce(new Error("ipc failed"));
        renderStep({ initialStartAtLogin: true }, failing);
        fireEvent.click(screen.getByRole("button", { name: t("done.openConsole") }));
        await screen.findByText(t("common.actionFailed"));
        expect((screen.getByRole("button", { name: t("done.openConsole") }) as HTMLButtonElement).disabled).toBe(false);
    });

    it("renders Portuguese copy", () => {
        renderStep({ t: pt });
        expect(screen.getByRole("heading", { level: 1, name: pt("done.title") })).not.toBeNull();
        expect(screen.getByRole("button", { name: pt("done.openConsole") })).not.toBeNull();
    });
});
