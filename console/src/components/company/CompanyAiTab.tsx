import { useEffect, useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";
import {
    IconArrowRight,
    SofaButton,
    SofaCard,
    SofaErrorState,
    SofaSkeleton,
    SofaStatusIndicator,
    SofaTag,
} from "@sofacoding/sofa-ui";
import { listAgents, type Agent } from "../../api/agents";
import { useCapabilities } from "../../api/capabilities";
import { useI18n } from "../../i18n";
import type { Org } from "../../api/client";
import { statusLabelKey, statusTone, modelUses } from "./companyData";
import { IconSparkles } from "../shell/icons";

export type CompanyAiTabProps = {
    org: Org;
    advanced: boolean;
};

function modelLabel(value: string, empty: string): string {
    return value.trim() === "" ? empty : value;
}

export function CompanyAiTab({ org, advanced }: CompanyAiTabProps) {
    const { translate: t } = useI18n();
    const navigate = useNavigate();
    const [agents, setAgents] = useState<Agent[] | null>(null);
    const [error, setError] = useState<string | null>(null);
    const [loading, setLoading] = useState(true);

    const load = () => {
        setLoading(true);
        setError(null);
        listAgents(org.id)
            .then((items) => setAgents(items))
            .catch((failure) => {
                setAgents(null);
                setError(
                    failure instanceof Error && failure.message !== ""
                        ? failure.message
                        : t("company.aiLoadErrorBody"),
                );
            })
            .finally(() => setLoading(false));
    };

    useEffect(() => {
        setAgents(null);
        load();
    }, [org.id]);

    const { capabilities } = useCapabilities(org.id);
    const instanceDefaultModel = (capabilities?.llm.default_model ?? "").trim();
    const instanceDefaultLabel =
        instanceDefaultModel === ""
            ? t("company.aiInstanceDefaultPlain")
            : t("company.aiInstanceDefault", { model: instanceDefaultModel });
    const uses = useMemo(() => (agents === null ? [] : modelUses(agents)), [agents]);
    const siblingConfigured = uses.some(
        (use) => use.provider.trim() !== "" || use.model.trim() !== "",
    );
    const configured = capabilities === null ? siblingConfigured : capabilities.llm.configured;
    const firstAgent = agents?.find((agent) => agent.status === "active") ?? agents?.[0] ?? null;

    return (
        <div className="poph-co-stack">
            {loading && agents === null ? (
                <div className="poph-co-panel" aria-busy="true">
                    <SofaSkeleton lines={4} />
                </div>
            ) : error !== null && agents === null ? (
                <SofaCard className="poph-co-state">
                    <SofaErrorState
                        title={t("company.aiLoadErrorTitle")}
                        description={error}
                        action={
                            <SofaButton variant="primary" onClick={load}>
                                {t("company.retry")}
                            </SofaButton>
                        }
                    />
                </SofaCard>
            ) : (
                <>
                    <section className="poph-co-panel" aria-labelledby="poph-co-ia">
                        <div className="poph-co-panel__head">
                            <div>
                                <h2 id="poph-co-ia" className="poph-co-panel__title">
                                    {t("company.aiTitle")}
                                </h2>
                                <p className="poph-co-muted poph-co-panel__subtitle">
                                    {t("company.aiInstallationNote")}
                                </p>
                            </div>
                            <SofaStatusIndicator
                                tone={configured ? "success" : "muted"}
                                className="poph-co-ai__status"
                            >
                                {configured
                                    ? t("company.aiConfigured")
                                    : t("company.aiNotConfigured")}
                            </SofaStatusIndicator>
                        </div>

                        {uses.length === 0 ? (
                            <p className="poph-co-empty">{t("company.aiNoAgents")}</p>
                        ) : (
                            <div className="poph-co-ai__uses">
                                {uses.map((use) => (
                                    <div
                                        key={`${use.provider}-${use.model}`}
                                        className="poph-co-ai__use"
                                    >
                                        <span className="poph-co-ai__icon">
                                            <IconSparkles size={17} aria-hidden="true" />
                                        </span>
                                        <span className="poph-co-ai__texts">
                                            <span className="poph-co-ai__model">
                                                {modelLabel(use.model, instanceDefaultLabel)}
                                            </span>
                                            <span className="poph-co-ai__provider">
                                                {use.provider.trim() === ""
                                                    ? t("company.aiProvider")
                                                    : use.provider}
                                                {" · "}
                                                {t(
                                                    use.agents.length === 1
                                                        ? "company.aiAgentsUsingOne"
                                                        : "company.aiAgentsUsingMany",
                                                    { count: use.agents.length },
                                                )}
                                            </span>
                                        </span>
                                    </div>
                                ))}
                            </div>
                        )}

                        <div className="poph-co-ai__actions">
                            <SofaButton
                                variant="secondary"
                                icon={<IconArrowRight size={14} aria-hidden="true" />}
                                onClick={() => navigate(`/orgs/${encodeURIComponent(org.id)}/agents`)}
                            >
                                {t("company.aiOpenAgents")}
                            </SofaButton>
                            {firstAgent !== null && (
                                <SofaButton
                                    variant="subtle"
                                    onClick={() =>
                                        navigate(
                                            `/orgs/${encodeURIComponent(org.id)}/agents/${encodeURIComponent(firstAgent.id)}/test-chat`,
                                        )
                                    }
                                >
                                    {t("company.aiTestAgent")}
                                </SofaButton>
                            )}
                        </div>
                    </section>

                    <section className="poph-co-panel" aria-labelledby="poph-co-ia-modelos">
                        <div className="poph-co-panel__head">
                            <div>
                                <h2 id="poph-co-ia-modelos" className="poph-co-panel__title">
                                    {t("company.aiModelsInUse")}
                                </h2>
                                <p className="poph-co-muted poph-co-panel__subtitle">
                                    {t("company.aiAdvancedBody")}
                                </p>
                            </div>
                        </div>

                        {agents !== null && agents.length > 0 ? (
                            <ul className="poph-co-ai__agents">
                                {agents.map((agent) => (
                                    <li key={agent.id} className="poph-co-ai__agent">
                                        <div className="poph-co-ai__agent-texts">
                                            <span className="poph-co-ai__agent-name">
                                                {agent.name}
                                            </span>
                                            <span className="poph-co-ai__agent-meta">
                                                <SofaTag tier="quiet">
                                                    {modelLabel(
                                                        agent.provider ?? "",
                                                        t("company.aiProvider"),
                                                    )}
                                                </SofaTag>
                                                <SofaTag tier="quiet">
                                                    {modelLabel(
                                                        agent.model ?? "",
                                                        instanceDefaultLabel,
                                                    )}
                                                </SofaTag>
                                            </span>
                                        </div>
                                        <SofaStatusIndicator
                                            tone={statusTone(agent.status)}
                                            className="poph-co-ai__agent-status"
                                        >
                                            {t(statusLabelKey(agent.status))}
                                        </SofaStatusIndicator>
                                        {advanced && (
                                            <SofaButton
                                                variant="secondary"
                                                size="sm"
                                                onClick={() =>
                                                    navigate(
                                                        `/orgs/${encodeURIComponent(org.id)}/agents/${encodeURIComponent(agent.id)}/avancado`,
                                                    )
                                                }
                                            >
                                                {t("company.aiAdvancedTitle")}
                                            </SofaButton>
                                        )}
                                    </li>
                                ))}
                            </ul>
                        ) : (
                            <p className="poph-co-empty">{t("company.aiNoAgents")}</p>
                        )}

                    </section>
                </>
            )}
        </div>
    );
}
