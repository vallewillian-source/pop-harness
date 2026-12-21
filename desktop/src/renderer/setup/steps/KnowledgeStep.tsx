import { useRef, type KeyboardEvent, type ReactNode } from "react";
import type { Translator } from "../../i18n";
import { Banner, OptionCard, SetupBrand, SetupHead, StepDots } from "../components";
import { useEscape } from "../useEscape";

const TITLE_ID = "setup-knowledge-title";

type KnowledgeOption = "now" | "later";

const OPTIONS: readonly KnowledgeOption[] = ["now", "later"];

export function KnowledgeStep({
    t,
    installModel,
    onInstallModelChange,
    onBack,
    onStart,
    saving,
    saveFailed,
}: {
    t: Translator;
    installModel: boolean;
    onInstallModelChange: (value: boolean) => void;
    onBack: () => void;
    onStart: () => void;
    saving: boolean;
    saveFailed: boolean;
}): ReactNode {
    const optionRefs = useRef<Record<KnowledgeOption, HTMLButtonElement | null>>({ now: null, later: null });
    const selected: KnowledgeOption = installModel ? "now" : "later";

    function handleKeyDown(event: KeyboardEvent<HTMLButtonElement>, option: KnowledgeOption): void {
        const index = OPTIONS.indexOf(option);
        let next: KnowledgeOption | null = null;
        if (event.key === "ArrowDown" || event.key === "ArrowRight") {
            next = OPTIONS[(index + 1) % OPTIONS.length] ?? null;
        } else if (event.key === "ArrowUp" || event.key === "ArrowLeft") {
            next = OPTIONS[(index - 1 + OPTIONS.length) % OPTIONS.length] ?? null;
        }
        if (next === null) {
            return;
        }
        event.preventDefault();
        onInstallModelChange(next === "now");
        optionRefs.current[next]?.focus();
    }

    useEscape(!saving, onBack);

    const recommendedLabel = t("setup.recommended");

    return (
        <main className="setup-page">
            <section
                className="setup-card setup-card--knowledge"
                aria-labelledby={TITLE_ID}
                aria-busy={saving || undefined}
            >
                <div className="setup-top">
                    <SetupBrand t={t} />
                    <StepDots current={4} total={4} t={t} />
                </div>
                <SetupHead
                    eyebrow={t("knowledge.eyebrow")}
                    title={t("knowledge.title")}
                    subtitle={t("knowledge.subtitle")}
                    titleId={TITLE_ID}
                />
                {saveFailed && (
                    <Banner tone="danger">
                        {t("common.actionFailed")}
                    </Banner>
                )}
                <div className="setup-options" role="radiogroup" aria-labelledby={TITLE_ID}>
                    <OptionCard
                        selected={selected === "now"}
                        recommended
                        recommendedLabel={recommendedLabel}
                        icon="download"
                        title={t("knowledge.now.title")}
                        body={t("knowledge.now.body")}
                        onSelect={() => onInstallModelChange(true)}
                        onKeyDown={(event) => handleKeyDown(event, "now")}
                        tabIndex={selected === "now" ? 0 : -1}
                        buttonRef={(node) => {
                            optionRefs.current.now = node;
                        }}
                    />
                    <OptionCard
                        selected={selected === "later"}
                        recommended={false}
                        recommendedLabel={recommendedLabel}
                        icon="sliders"
                        title={t("knowledge.later.title")}
                        body={t("knowledge.later.body")}
                        onSelect={() => onInstallModelChange(false)}
                        onKeyDown={(event) => handleKeyDown(event, "later")}
                        tabIndex={selected === "later" ? 0 : -1}
                        buttonRef={(node) => {
                            optionRefs.current.later = node;
                        }}
                    />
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
                        onClick={onStart}
                        disabled={saving}
                    >
                        {t("knowledge.startInstall")}
                    </button>
                </div>
            </section>
        </main>
    );
}
