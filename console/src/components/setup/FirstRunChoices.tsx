import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { IconBuilding, SofaBanner, SofaButton, SofaCard } from "@sofacoding/sofa-ui";
import { IconSparkles } from "../shell/icons";
import { listAgents } from "../../api/agents";
import { ApiError } from "../../api/client";
import { createExampleOrg } from "../../api/exampleOrg";
import { useI18n } from "../../i18n";
import { saveExampleQuestions } from "./exampleQuestions";
import "../../styles/setup.css";

export type FirstRunChoicesProps = {
    onStartFromScratch: (trigger?: HTMLButtonElement | null) => void;
    onExampleCreated?: () => Promise<void> | void;
};

export function FirstRunChoices({ onStartFromScratch, onExampleCreated }: FirstRunChoicesProps) {
    const { translate: t } = useI18n();
    const navigate = useNavigate();
    const [creating, setCreating] = useState(false);
    const [error, setError] = useState<string | null>(null);

    async function tryExample() {
        if (creating) return;
        setCreating(true);
        setError(null);
        try {
            const result = await createExampleOrg();
            const agents = await listAgents(result.org.id);
            const agent = agents.find((item) => item.status === "active") ?? agents[0];
            if (agent === undefined) {
                setError(t("setup.exampleNoAssistant"));
                return;
            }
            const notice =
                typeof result.notice === "string" && result.notice.trim() !== ""
                    ? result.notice
                    : null;
            const questions = result.suggested_questions
                .map((question) => question.trim())
                .filter((question) => question !== "");
            saveExampleQuestions(result.org.id, agent.id, { questions, notice });
            try {
                await onExampleCreated?.();
            } catch {
                void 0;
            }
            navigate(
                `/orgs/${encodeURIComponent(result.org.id)}/agents/${encodeURIComponent(agent.id)}/test-chat`,
                { state: { exampleQuestions: { questions, notice } } },
            );
        } catch (failure) {
            setError(
                failure instanceof ApiError && failure.status === 403
                    ? t("setup.forbidden")
                    : t("setup.exampleErrorBody"),
            );
        } finally {
            setCreating(false);
        }
    }

    return (
        <SofaCard padding="lg" className="poph-setup poph-setup--choices">
            <div className="poph-setup__head">
                <span className="poph-setup__icon" aria-hidden="true">
                    <IconSparkles size={18} />
                </span>
                <div className="poph-setup__heading">
                    <h2 className="poph-setup__title">{t("setup.firstRunTitle")}</h2>
                </div>
            </div>
            {creating && (
                <SofaBanner tone="info">{t("setup.exampleCreating")}</SofaBanner>
            )}
            {error !== null && (
                <SofaBanner tone="danger" title={t("setup.exampleErrorTitle")}>
                    {error}
                </SofaBanner>
            )}
            <div className="poph-setup__options">
                <section className="poph-setup__option" aria-labelledby="poph-setup-example-title">
                    <h3 id="poph-setup-example-title" className="poph-setup__option-title">
                        {t("setup.exampleTitle")}
                    </h3>
                    <p className="poph-setup__text">{t("setup.exampleBody")}</p>
                    <div className="poph-setup__option-action">
                        <SofaButton
                            variant="primary"
                            icon={<IconBuilding aria-hidden="true" />}
                            loading={creating}
                            onClick={() => void tryExample()}
                        >
                            {t("setup.exampleAction")}
                        </SofaButton>
                    </div>
                </section>
                <section className="poph-setup__option" aria-labelledby="poph-setup-scratch-title">
                    <h3 id="poph-setup-scratch-title" className="poph-setup__option-title">
                        {t("setup.scratchTitle")}
                    </h3>
                    <p className="poph-setup__text">{t("setup.scratchBody")}</p>
                    <div className="poph-setup__option-action">
                        <SofaButton
                            variant="secondary"
                            disabled={creating}
                            onClick={(event) => onStartFromScratch(event.currentTarget)}
                        >
                            {t("setup.scratchAction")}
                        </SofaButton>
                    </div>
                </section>
            </div>
        </SofaCard>
    );
}
