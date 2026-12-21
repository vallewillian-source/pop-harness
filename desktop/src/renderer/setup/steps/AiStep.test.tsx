import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createTranslator } from "../../i18n";
import { AiStep, type AiTestState } from "./AiStep";

const pt = createTranslator("pt-BR");

afterEach(() => {
    cleanup();
});

function renderStep(overrides: Partial<Parameters<typeof AiStep>[0]> = {}) {
    const props: Parameters<typeof AiStep>[0] = {
        t: createTranslator("en-US"),
        urlBase: "https://api.openai.com/v1",
        model: "gpt-4.1-mini",
        apiKey: "sk-test-key",
        testState: { status: "idle" },
        onUrlBaseChange: vi.fn(),
        onModelChange: vi.fn(),
        onApiKeyChange: vi.fn(),
        onTest: vi.fn(),
        onConfigureLater: vi.fn(),
        onBack: vi.fn(),
        onContinue: vi.fn(),
        saving: false,
        saveFailed: false,
        ...overrides,
    };
    render(<AiStep {...props} />);
    return props;
}

function field(label: string): HTMLInputElement {
    return screen.getByLabelText(label) as HTMLInputElement;
}

describe("AiStep", () => {
    it("renders the provider fields, hint and idle actions", () => {
        const props = renderStep();
        expect(screen.getByRole("heading", { level: 1, name: props.t("ai.title") })).not.toBeNull();
        expect(screen.getByText(props.t("ai.eyebrow"))).not.toBeNull();
        expect(screen.getByText(props.t("setup.stepCounter", { current: 3, total: 4 }))).not.toBeNull();
        expect(field(props.t("ai.baseUrlLabel")).value).toBe("https://api.openai.com/v1");
        expect(field(props.t("ai.modelLabel")).value).toBe("gpt-4.1-mini");
        const key = field(props.t("ai.apiKeyLabel"));
        expect(key.type).toBe("password");
        expect(key.value).toBe("sk-test-key");
        expect(screen.getByText(props.t("ai.apiKeyHint"))).not.toBeNull();
        expect(screen.getByRole("button", { name: props.t("ai.test") })).not.toBeNull();
        expect(screen.getByRole("button", { name: props.t("ai.configureLater") })).not.toBeNull();
        expect(screen.getByRole("button", { name: props.t("setup.continue") })).not.toBeNull();
        expect(screen.getByRole("button", { name: props.t("setup.back") })).not.toBeNull();
    });

    it("notifies the field changes", () => {
        const props = renderStep();
        fireEvent.change(field(props.t("ai.baseUrlLabel")), { target: { value: "https://llm.example/v1" } });
        fireEvent.change(field(props.t("ai.modelLabel")), { target: { value: "model-b" } });
        fireEvent.change(field(props.t("ai.apiKeyLabel")), { target: { value: "sk-new" } });
        expect(props.onUrlBaseChange).toHaveBeenCalledWith("https://llm.example/v1");
        expect(props.onModelChange).toHaveBeenCalledWith("model-b");
        expect(props.onApiKeyChange).toHaveBeenCalledWith("sk-new");
    });

    it("tests the connection only with a valid provider address and model", () => {
        const props = renderStep();
        fireEvent.click(screen.getByRole("button", { name: props.t("ai.test") }));
        expect(props.onTest).toHaveBeenCalledTimes(1);
        cleanup();

        const empty = renderStep({ urlBase: "", model: "" });
        fireEvent.click(screen.getByRole("button", { name: empty.t("ai.test") }));
        expect(empty.onTest).not.toHaveBeenCalled();
        expect(screen.getByText(empty.t("ai.required"))).not.toBeNull();
        expect(field(empty.t("ai.baseUrlLabel")).getAttribute("aria-invalid")).toBe("true");
        cleanup();

        const invalid = renderStep({ urlBase: "ftp://example.com", model: "model-b" });
        fireEvent.click(screen.getByRole("button", { name: invalid.t("ai.test") }));
        expect(invalid.onTest).not.toHaveBeenCalled();
        expect(screen.getByText(invalid.t("ai.invalidUrl"))).not.toBeNull();
    });

    it("shows the testing state with a disabled action", () => {
        const props = renderStep({ testState: { status: "testing" } });
        expect(screen.getByText(props.t("ai.testingBanner", { model: "gpt-4.1-mini" }))).not.toBeNull();
        const testButton = screen.getByRole("button", { name: props.t("ai.testing") }) as HTMLButtonElement;
        expect(testButton.disabled).toBe(true);
        expect((screen.getByRole("button", { name: props.t("ai.configureLater") }) as HTMLButtonElement).disabled).toBe(
            true,
        );
        expect((screen.getByRole("button", { name: props.t("setup.continue") }) as HTMLButtonElement).disabled).toBe(
            true,
        );
        fireEvent.keyDown(document, { key: "Escape" });
        expect(props.onBack).not.toHaveBeenCalled();
    });

    it("shows the success and failure results", () => {
        const success: AiTestState = { status: "success", model: "gpt-4.1-mini", ms: 312 };
        const okProps = renderStep({ testState: success });
        expect(screen.getByText(okProps.t("ai.testSuccess", { model: "gpt-4.1-mini", ms: 312 }))).not.toBeNull();
        cleanup();
        const failed = renderStep({ testState: { status: "failure" } });
        expect(screen.getByText(failed.t("ai.testFailure"))).not.toBeNull();
    });

    it("configures later from the link and when both fields are empty", () => {
        const props = renderStep();
        fireEvent.click(screen.getByRole("button", { name: props.t("ai.configureLater") }));
        expect(props.onConfigureLater).toHaveBeenCalledTimes(1);
        cleanup();
        const empty = renderStep({ urlBase: "  ", model: "  " });
        fireEvent.click(screen.getByRole("button", { name: empty.t("setup.continue") }));
        expect(empty.onConfigureLater).toHaveBeenCalledTimes(1);
        expect(empty.onContinue).not.toHaveBeenCalled();
    });

    it("refuses to continue with a partial or invalid configuration", () => {
        const partial = renderStep({ urlBase: "https://api.openai.com/v1", model: "" });
        fireEvent.click(screen.getByRole("button", { name: partial.t("setup.continue") }));
        expect(partial.onContinue).not.toHaveBeenCalled();
        expect(screen.getByText(partial.t("ai.required"))).not.toBeNull();
        cleanup();
        const invalid = renderStep({ urlBase: "not-a-url", model: "gpt-4.1-mini" });
        fireEvent.click(screen.getByRole("button", { name: invalid.t("setup.continue") }));
        expect(invalid.onContinue).not.toHaveBeenCalled();
        expect(screen.getByText(invalid.t("ai.invalidUrl"))).not.toBeNull();
        cleanup();
        const valid = renderStep();
        fireEvent.click(screen.getByRole("button", { name: valid.t("setup.continue") }));
        expect(valid.onContinue).toHaveBeenCalledTimes(1);
    });

    it("shows the saving failure and disables the actions", () => {
        const props = renderStep({ saving: true, saveFailed: true });
        expect(screen.getByText(props.t("common.actionFailed"))).not.toBeNull();
        expect((screen.getByRole("button", { name: props.t("setup.back") }) as HTMLButtonElement).disabled).toBe(true);
        expect((screen.getByRole("button", { name: props.t("setup.continue") }) as HTMLButtonElement).disabled).toBe(
            true,
        );
    });

    it("goes back through the button and Escape when idle", () => {
        const props = renderStep();
        fireEvent.click(screen.getByRole("button", { name: props.t("setup.back") }));
        expect(props.onBack).toHaveBeenCalledTimes(1);
        fireEvent.keyDown(document, { key: "Escape" });
        expect(props.onBack).toHaveBeenCalledTimes(2);
    });

    it("renders Portuguese copy", () => {
        renderStep({ t: pt });
        expect(screen.getByRole("heading", { level: 1, name: pt("ai.title") })).not.toBeNull();
        expect(screen.getByRole("button", { name: pt("ai.test") })).not.toBeNull();
        expect(screen.getByRole("button", { name: pt("ai.configureLater") })).not.toBeNull();
    });
});
