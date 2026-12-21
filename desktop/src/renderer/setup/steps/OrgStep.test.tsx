import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createTranslator } from "../../i18n";
import { OrgStep } from "./OrgStep";

const pt = createTranslator("pt-BR");

afterEach(() => {
    cleanup();
});

function renderStep(overrides: Partial<Parameters<typeof OrgStep>[0]> = {}) {
    const props: Parameters<typeof OrgStep>[0] = {
        t: createTranslator("en-US"),
        name: "My organization",
        language: "en-US",
        onNameChange: vi.fn(),
        onLanguageChange: vi.fn(),
        onBack: vi.fn(),
        onContinue: vi.fn(),
        saving: false,
        saveFailed: false,
        ...overrides,
    };
    render(<OrgStep {...props} />);
    return props;
}

describe("OrgStep", () => {
    it("renders the organization form with the default name and language", () => {
        const props = renderStep({ name: "My organization", language: "pt-BR" });
        expect(screen.getByRole("heading", { level: 1, name: props.t("org.title") })).not.toBeNull();
        expect(screen.getByText(props.t("org.eyebrow"))).not.toBeNull();
        expect(screen.getByText(props.t("setup.stepCounter", { current: 2, total: 4 }))).not.toBeNull();
        const nameInput = screen.getByLabelText(props.t("org.nameLabel")) as HTMLInputElement;
        expect(nameInput.value).toBe("My organization");
        expect(nameInput.getAttribute("placeholder")).toBe(props.t("org.namePlaceholder"));
        expect(screen.getByText(props.t("org.nameHint"))).not.toBeNull();
        const select = screen.getByLabelText(props.t("org.langLabel")) as HTMLSelectElement;
        expect(select.value).toBe("pt-BR");
        expect(screen.getByText(props.t("org.langHint"))).not.toBeNull();
        expect(screen.getByRole("option", { name: props.t("org.langEnUS") })).not.toBeNull();
        expect(screen.getByRole("option", { name: props.t("org.langPtBR") })).not.toBeNull();
    });

    it("changes the name and language through the callbacks", () => {
        const props = renderStep();
        const nameInput = screen.getByLabelText(props.t("org.nameLabel"));
        fireEvent.change(nameInput, { target: { value: "Acme" } });
        expect(props.onNameChange).toHaveBeenCalledWith("Acme");
        fireEvent.change(screen.getByLabelText(props.t("org.langLabel")), { target: { value: "pt-BR" } });
        expect(props.onLanguageChange).toHaveBeenCalledWith("pt-BR");
        fireEvent.change(screen.getByLabelText(props.t("org.langLabel")), { target: { value: "bogus" } });
        expect(props.onLanguageChange).toHaveBeenLastCalledWith("en-US");
    });

    it("refuses an empty organization name with an inline error and focuses the field", () => {
        const props = renderStep({ name: "   " });
        const nameInput = screen.getByLabelText(props.t("org.nameLabel")) as HTMLInputElement;
        fireEvent.click(screen.getByRole("button", { name: props.t("setup.continue") }));
        expect(props.onContinue).not.toHaveBeenCalled();
        expect(screen.getByText(props.t("org.nameRequired"))).not.toBeNull();
        expect(nameInput.getAttribute("aria-invalid")).toBe("true");
        expect(nameInput.getAttribute("aria-describedby")).toContain("setup-org-name-error");
        expect(document.activeElement).toBe(nameInput);
    });

    it("continues with a valid name", () => {
        const props = renderStep({ name: "Acme" });
        fireEvent.click(screen.getByRole("button", { name: props.t("setup.continue") }));
        expect(props.onContinue).toHaveBeenCalledTimes(1);
        expect(screen.queryByText(props.t("org.nameRequired"))).toBeNull();
    });

    it("disables the actions while saving and shows the failure banner", () => {
        const props = renderStep({ saving: true, saveFailed: true });
        expect(screen.getByText(props.t("common.actionFailed"))).not.toBeNull();
        expect((screen.getByRole("button", { name: props.t("setup.continue") }) as HTMLButtonElement).disabled).toBe(true);
        expect((screen.getByRole("button", { name: props.t("setup.back") }) as HTMLButtonElement).disabled).toBe(true);
        expect((screen.getByLabelText(props.t("org.nameLabel")) as HTMLInputElement).disabled).toBe(true);
        fireEvent.keyDown(document, { key: "Escape" });
        expect(props.onBack).not.toHaveBeenCalled();
    });

    it("goes back through the button and Escape", () => {
        const props = renderStep();
        fireEvent.click(screen.getByRole("button", { name: props.t("setup.back") }));
        expect(props.onBack).toHaveBeenCalledTimes(1);
        fireEvent.keyDown(document, { key: "Escape" });
        expect(props.onBack).toHaveBeenCalledTimes(2);
    });

    it("renders Portuguese copy", () => {
        renderStep({ t: pt });
        expect(screen.getByRole("heading", { level: 1, name: pt("org.title") })).not.toBeNull();
        expect(screen.getByRole("button", { name: pt("setup.continue") })).not.toBeNull();
    });
});
