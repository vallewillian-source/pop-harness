import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createTranslator } from "../../i18n";
import { KnowledgeStep } from "./KnowledgeStep";

const pt = createTranslator("pt-BR");

function byName(value: string): (name: string) => boolean {
    return (name) => name.includes(value);
}

afterEach(() => {
    cleanup();
});

function renderStep(overrides: Partial<Parameters<typeof KnowledgeStep>[0]> = {}) {
    const props: Parameters<typeof KnowledgeStep>[0] = {
        t: createTranslator("en-US"),
        installModel: true,
        onInstallModelChange: vi.fn(),
        onBack: vi.fn(),
        onStart: vi.fn(),
        saving: false,
        saveFailed: false,
        ...overrides,
    };
    render(<KnowledgeStep {...props} />);
    return props;
}

describe("KnowledgeStep", () => {
    it("renders the two download choices with the model download selected and recommended", () => {
        const props = renderStep();
        expect(screen.getByRole("heading", { level: 1, name: props.t("knowledge.title") })).not.toBeNull();
        expect(screen.getByText(props.t("knowledge.eyebrow"))).not.toBeNull();
        expect(screen.getByText(props.t("setup.stepCounter", { current: 4, total: 4 }))).not.toBeNull();
        const now = screen.getByRole("radio", { name: byName(props.t("knowledge.now.title")) });
        const later = screen.getByRole("radio", { name: byName(props.t("knowledge.later.title")) });
        expect(now.getAttribute("aria-checked")).toBe("true");
        expect(later.getAttribute("aria-checked")).toBe("false");
        expect(screen.getByText(props.t("setup.recommended"))).not.toBeNull();
        expect(screen.getByText(props.t("knowledge.now.body"))).not.toBeNull();
        expect(screen.getByText(props.t("knowledge.later.body"))).not.toBeNull();
        expect(screen.getByRole("button", { name: props.t("knowledge.startInstall") })).not.toBeNull();
        expect(screen.getByRole("button", { name: props.t("setup.back") })).not.toBeNull();
    });

    it("switches to the later option by click and keyboard", () => {
        const props = renderStep();
        fireEvent.click(screen.getByRole("radio", { name: byName(props.t("knowledge.later.title")) }));
        expect(props.onInstallModelChange).toHaveBeenCalledWith(false);
        cleanup();
        const keyboard = renderStep();
        const now = screen.getByRole("radio", { name: byName(keyboard.t("knowledge.now.title")) });
        fireEvent.keyDown(now, { key: "ArrowDown" });
        expect(keyboard.onInstallModelChange).toHaveBeenCalledWith(false);
        expect(document.activeElement).toBe(
            screen.getByRole("radio", { name: byName(keyboard.t("knowledge.later.title")) }),
        );
    });

    it("prefills the later option when installModel is false", () => {
        const props = renderStep({ installModel: false });
        expect(
            screen.getByRole("radio", { name: byName(props.t("knowledge.later.title")) }).getAttribute("aria-checked"),
        ).toBe("true");
        expect(
            screen.getByRole("radio", { name: byName(props.t("knowledge.now.title")) }).getAttribute("aria-checked"),
        ).toBe("false");
    });

    it("starts the installation and goes back", () => {
        const props = renderStep();
        fireEvent.click(screen.getByRole("button", { name: props.t("knowledge.startInstall") }));
        expect(props.onStart).toHaveBeenCalledTimes(1);
        fireEvent.click(screen.getByRole("button", { name: props.t("setup.back") }));
        expect(props.onBack).toHaveBeenCalledTimes(1);
        fireEvent.keyDown(document, { key: "Escape" });
        expect(props.onBack).toHaveBeenCalledTimes(2);
    });

    it("disables the actions while saving and shows the failure banner", () => {
        const props = renderStep({ saving: true, saveFailed: true });
        expect(screen.getByText(props.t("common.actionFailed"))).not.toBeNull();
        expect((screen.getByRole("button", { name: props.t("knowledge.startInstall") }) as HTMLButtonElement).disabled).toBe(
            true,
        );
        fireEvent.keyDown(document, { key: "Escape" });
        expect(props.onBack).not.toHaveBeenCalled();
    });

    it("renders Portuguese copy", () => {
        renderStep({ t: pt });
        expect(screen.getByRole("heading", { level: 1, name: pt("knowledge.title") })).not.toBeNull();
        expect(screen.getByRole("button", { name: pt("knowledge.startInstall") })).not.toBeNull();
    });
});
