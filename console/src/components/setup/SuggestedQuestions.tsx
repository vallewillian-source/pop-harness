import { SofaBanner } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import type { ExampleQuestions } from "./exampleQuestions";
import "../../styles/setup.css";

export type SuggestedQuestionsProps = {
    value: ExampleQuestions;
    onPick: (question: string) => void;
    busy?: boolean;
};

export function SuggestedQuestions({ value, onPick, busy = false }: SuggestedQuestionsProps) {
    const { translate: t } = useI18n();
    return (
        <section className="poph-setup-suggested" aria-labelledby="poph-setup-suggested-title">
            {value.notice !== null && (
                <SofaBanner tone="warn" title={t("setup.indexPendingTitle")}>
                    {t("setup.indexPendingBody")}
                </SofaBanner>
            )}
            <div className="poph-setup-suggested__head">
                <h3 id="poph-setup-suggested-title" className="poph-setup-suggested__title">
                    {t("setup.suggestedTitle")}
                </h3>
                <p className="poph-setup-suggested__hint">{t("setup.suggestedDescription")}</p>
            </div>
            <ul className="poph-setup-suggested__list">
                {value.questions.map((question, index) => (
                    <li key={`${index}-${question}`}>
                        <button
                            type="button"
                            className="poph-setup-suggested__item"
                            disabled={busy}
                            onClick={() => onPick(question)}
                        >
                            {question}
                        </button>
                    </li>
                ))}
            </ul>
        </section>
    );
}
