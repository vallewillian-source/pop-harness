import { useRef, useState, type ReactNode } from "react";
import type { Locale } from "../../../shared/bridge";
import type { Translator } from "../../i18n";
import { Banner, SetupBrand, SetupHead, StepDots } from "../components";
import { Icon } from "../icons";
import { useEscape } from "../useEscape";

const TITLE_ID = "setup-org-title";
const NAME_ID = "setup-org-name";
const NAME_HINT_ID = "setup-org-name-hint";
const NAME_ERROR_ID = "setup-org-name-error";
const LANGUAGE_ID = "setup-org-language";
const LANGUAGE_HINT_ID = "setup-org-language-hint";

export function OrgStep({
    t,
    name,
    language,
    onNameChange,
    onLanguageChange,
    onBack,
    onContinue,
    saving,
    saveFailed,
}: {
    t: Translator;
    name: string;
    language: Locale;
    onNameChange: (value: string) => void;
    onLanguageChange: (value: Locale) => void;
    onBack: () => void;
    onContinue: () => void;
    saving: boolean;
    saveFailed: boolean;
}): ReactNode {
    const [submitted, setSubmitted] = useState(false);
    const inputRef = useRef<HTMLInputElement>(null);
    const nameInvalid = submitted && name.trim() === "";

    function handleContinue(): void {
        if (saving) {
            return;
        }
        if (name.trim() === "") {
            setSubmitted(true);
            inputRef.current?.focus();
            return;
        }
        onContinue();
    }

    useEscape(!saving, onBack);

    return (
        <main className="setup-page">
            <section className="setup-card setup-card--org" aria-labelledby={TITLE_ID} aria-busy={saving || undefined}>
                <div className="setup-top">
                    <SetupBrand t={t} />
                    <StepDots current={2} total={4} t={t} />
                </div>
                <SetupHead
                    eyebrow={t("org.eyebrow")}
                    title={t("org.title")}
                    subtitle={t("org.subtitle")}
                    titleId={TITLE_ID}
                />
                {saveFailed && (
                    <Banner tone="danger">
                        {t("common.actionFailed")}
                    </Banner>
                )}
                <div className="setup-field">
                    <label className="setup-field__label" htmlFor={NAME_ID}>
                        {t("org.nameLabel")}
                    </label>
                    <input
                        id={NAME_ID}
                        ref={inputRef}
                        className="setup-input"
                        type="text"
                        autoComplete="organization"
                        spellCheck={false}
                        placeholder={t("org.namePlaceholder")}
                        value={name}
                        disabled={saving}
                        aria-invalid={nameInvalid ? true : undefined}
                        aria-describedby={nameInvalid ? `${NAME_HINT_ID} ${NAME_ERROR_ID}` : NAME_HINT_ID}
                        onChange={(event) => onNameChange(event.target.value)}
                    />
                    <p id={NAME_HINT_ID} className="setup-field__hint">
                        {t("org.nameHint")}
                    </p>
                    {nameInvalid && (
                        <p id={NAME_ERROR_ID} className="setup-field__error" role="alert">
                            <Icon name="alert" size={14} strokeWidth={1.7} />
                            <span>{t("org.nameRequired")}</span>
                        </p>
                    )}
                </div>
                <div className="setup-field">
                    <label className="setup-field__label" htmlFor={LANGUAGE_ID}>
                        {t("org.langLabel")}
                    </label>
                    <div className="setup-select">
                        <select
                            id={LANGUAGE_ID}
                            className="setup-input setup-select__control"
                            value={language}
                            disabled={saving}
                            aria-describedby={LANGUAGE_HINT_ID}
                            onChange={(event) => onLanguageChange(event.target.value === "pt-BR" ? "pt-BR" : "en-US")}
                        >
                            <option value="en-US">{t("org.langEnUS")}</option>
                            <option value="pt-BR">{t("org.langPtBR")}</option>
                        </select>
                        <Icon name="chevron_down" size={14} className="setup-select__icon" />
                    </div>
                    <p id={LANGUAGE_HINT_ID} className="setup-field__hint">
                        {t("org.langHint")}
                    </p>
                </div>
                <div className="setup-actions setup-actions--spread">
                    <button
                        type="button"
                        className="setup-button setup-button--secondary"
                        onClick={onBack}
                        disabled={saving}
                    >
                        {t("setup.back")}
                    </button>
                    <button
                        type="button"
                        className="setup-button setup-button--primary"
                        onClick={handleContinue}
                        disabled={saving}
                    >
                        {t("setup.continue")}
                    </button>
                </div>
            </section>
        </main>
    );
}
