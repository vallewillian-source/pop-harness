import { useState, type ReactNode } from "react";
import type { Translator } from "../../i18n";
import { Banner, SetupBrand, SetupHead, StepDots } from "../components";
import { isValidProviderUrl } from "../format";
import { Icon } from "../icons";
import { useEscape } from "../useEscape";

const TITLE_ID = "setup-ai-title";
const URL_ID = "setup-ai-url";
const URL_ERROR_ID = "setup-ai-url-error";
const MODEL_ID = "setup-ai-model";
const KEY_ID = "setup-ai-key";
const KEY_HINT_ID = "setup-ai-key-hint";

export type AiTestState =
    | { status: "idle" }
    | { status: "testing" }
    | { status: "success"; model: string; ms: number }
    | { status: "failure" };

type FormError = "required" | "invalidUrl" | null;

export function AiStep({
    t,
    urlBase,
    model,
    apiKey,
    testState,
    onUrlBaseChange,
    onModelChange,
    onApiKeyChange,
    onTest,
    onConfigureLater,
    onBack,
    onContinue,
    saving,
    saveFailed,
}: {
    t: Translator;
    urlBase: string;
    model: string;
    apiKey: string;
    testState: AiTestState;
    onUrlBaseChange: (value: string) => void;
    onModelChange: (value: string) => void;
    onApiKeyChange: (value: string) => void;
    onTest: () => void;
    onConfigureLater: () => void;
    onBack: () => void;
    onContinue: () => void;
    saving: boolean;
    saveFailed: boolean;
}): ReactNode {
    const [formError, setFormError] = useState<FormError>(null);
    const testing = testState.status === "testing";
    const busy = saving || testing;

    function validate(): FormError {
        const url = urlBase.trim();
        const name = model.trim();
        if (url === "" || name === "") {
            return "required";
        }
        if (!isValidProviderUrl(url)) {
            return "invalidUrl";
        }
        return null;
    }

    function handleTest(): void {
        if (busy) {
            return;
        }
        const error = validate();
        setFormError(error);
        if (error === null) {
            onTest();
        }
    }

    function handleContinue(): void {
        if (busy) {
            return;
        }
        if (urlBase.trim() === "" && model.trim() === "") {
            onConfigureLater();
            return;
        }
        const error = validate();
        setFormError(error);
        if (error === null) {
            onContinue();
        }
    }

    function handleConfigureLater(): void {
        if (busy) {
            return;
        }
        setFormError(null);
        onConfigureLater();
    }

    const errorText =
        formError === null ? null : formError === "required" ? t("ai.required") : t("ai.invalidUrl");

    useEscape(!busy, onBack);

    return (
        <main className="setup-page">
            <section className="setup-card setup-card--ai" aria-labelledby={TITLE_ID} aria-busy={saving || undefined}>
                <div className="setup-top">
                    <SetupBrand t={t} />
                    <StepDots current={3} total={4} t={t} />
                </div>
                <SetupHead
                    eyebrow={t("ai.eyebrow")}
                    title={t("ai.title")}
                    subtitle={t("ai.subtitle")}
                    titleId={TITLE_ID}
                />
                {saveFailed && (
                    <Banner tone="danger">
                        {t("common.actionFailed")}
                    </Banner>
                )}
                <div className="setup-field">
                    <label className="setup-field__label" htmlFor={URL_ID}>
                        {t("ai.baseUrlLabel")}
                    </label>
                    <input
                        id={URL_ID}
                        className="setup-input setup-input--mono"
                        type="text"
                        inputMode="url"
                        autoComplete="off"
                        autoCapitalize="none"
                        autoCorrect="off"
                        spellCheck={false}
                        value={urlBase}
                        disabled={busy}
                        aria-invalid={formError !== null ? true : undefined}
                        aria-describedby={formError !== null ? URL_ERROR_ID : undefined}
                        onChange={(event) => {
                            setFormError(null);
                            onUrlBaseChange(event.target.value);
                        }}
                    />
                    {errorText !== null && (
                        <p id={URL_ERROR_ID} className="setup-field__error" role="alert">
                            <Icon name="alert" size={14} strokeWidth={1.7} />
                            <span>{errorText}</span>
                        </p>
                    )}
                </div>
                <div className="setup-row">
                    <div className="setup-field setup-row__cell">
                        <label className="setup-field__label" htmlFor={MODEL_ID}>
                            {t("ai.modelLabel")}
                        </label>
                        <input
                            id={MODEL_ID}
                            className="setup-input setup-input--mono"
                            type="text"
                            autoComplete="off"
                            autoCapitalize="none"
                            autoCorrect="off"
                            spellCheck={false}
                            value={model}
                            disabled={busy}
                            aria-invalid={formError !== null ? true : undefined}
                            aria-describedby={formError !== null ? URL_ERROR_ID : undefined}
                            onChange={(event) => {
                                setFormError(null);
                                onModelChange(event.target.value);
                            }}
                        />
                    </div>
                    <div className="setup-field setup-row__cell">
                        <label className="setup-field__label" htmlFor={KEY_ID}>
                            {t("ai.apiKeyLabel")}
                        </label>
                        <input
                            id={KEY_ID}
                            className="setup-input setup-input--mono"
                            type="password"
                            autoComplete="off"
                            autoCapitalize="none"
                            autoCorrect="off"
                            spellCheck={false}
                            value={apiKey}
                            disabled={busy}
                            aria-describedby={KEY_HINT_ID}
                            onChange={(event) => onApiKeyChange(event.target.value)}
                        />
                    </div>
                </div>
                <div className="setup-field">
                    <p id={KEY_HINT_ID} className="setup-field__hint">
                        {t("ai.apiKeyHint")}
                    </p>
                </div>
                {testState.status === "testing" && (
                    <Banner tone="info" icon="loader">
                        {t("ai.testingBanner", { model: model.trim() })}
                    </Banner>
                )}
                {testState.status === "success" && (
                    <Banner tone="success">
                        {t("ai.testSuccess", { model: testState.model, ms: testState.ms })}
                    </Banner>
                )}
                {testState.status === "failure" && (
                    <Banner tone="danger">
                        {t("ai.testFailure")}
                    </Banner>
                )}
                <div className="setup-test-row">
                    <button
                        type="button"
                        className="setup-button setup-button--secondary setup-button--sm"
                        onClick={handleTest}
                        disabled={busy}
                    >
                        <Icon
                            name={testing ? "loader" : "wifi"}
                            size={14}
                            strokeWidth={1.7}
                            className={testing ? "setup-spin" : undefined}
                        />
                        {testing ? t("ai.testing") : t("ai.test")}
                    </button>
                    <button
                        type="button"
                        className="setup-button setup-button--link setup-button--sm"
                        onClick={handleConfigureLater}
                        disabled={busy}
                    >
                        {t("ai.configureLater")}
                    </button>
                </div>
                <div className="setup-actions setup-actions--spread">
                    <button
                        type="button"
                        className="setup-button setup-button--secondary"
                        onClick={onBack}
                        disabled={busy}
                    >
                        {t("setup.back")}
                    </button>
                    <button
                        type="button"
                        className="setup-button setup-button--primary"
                        onClick={handleContinue}
                        disabled={busy}
                    >
                        {t("setup.continue")}
                    </button>
                </div>
            </section>
        </main>
    );
}
