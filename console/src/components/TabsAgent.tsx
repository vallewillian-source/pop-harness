
import { useEffect, useId, useRef, type KeyboardEvent, type ReactNode } from "react";
import { IconArrowLeft, SofaIconButton } from "@sofacoding/sofa-ui";
import { useGuardChanges } from "../components/GuardChanges";
import { publishNameAgent } from "../components/nameAgent";
import { publishAgentModel } from "../components/agentModel";
import { translate, useI18n } from "../i18n";
import type { TranslationKey } from "../i18n/catalog";
import "../styles/agents.css";

export type IdTabAgent =
    | "instructions"
    | "knowledge-base"
    | "files"
    | "routing"
    | "integrations"
    | "model-jev"
    | "test-chat";

type Tab = {
    id: IdTabAgent;
    labelKey: TranslationKey;
    route: string;
};

export const TABS_AGENT: readonly Tab[] = [
    { id: "instructions", labelKey: "agents.tabInstructions", route: "instructions" },
    { id: "knowledge-base", labelKey: "agents.tabKnowledge", route: "knowledge-base" },
    { id: "files", labelKey: "agents.tabFiles", route: "files" },
    { id: "routing", labelKey: "agents.tabRouting", route: "routing" },
    { id: "integrations", labelKey: "agents.tabIntegrations", route: "integrations" },
    { id: "model-jev", labelKey: "agents.tabModelJev", route: "model-jev" },
    { id: "test-chat", labelKey: "agents.tabTestChat", route: "test-chat" },
] as const;

export type TabsAgentProps = {
    org: string;
    agent: string;
    active: IdTabAgent;
    name?: string;
    model?: string | null;
};

export function TabsAgent({ org, agent, active, name, model }: TabsAgentProps) {
    const { translate: t } = useI18n();
    const guard = useGuardChanges();
    const refs = useRef<Array<HTMLButtonElement | null>>([]);

    useEffect(() => {
        if (name) publishNameAgent(agent, name);
        publishAgentModel(agent, model ?? null);
    }, [agent, name, model]);

    function trocar(id: IdTabAgent) {
        const tab = TABS_AGENT.find((candidate) => candidate.id === id);
        if (!tab || id === active) return;
        guard.tryNavigate(
            `/orgs/${encodeURIComponent(org)}/agents/${encodeURIComponent(agent)}/${tab.route}`,
        );
    }

    function moveFocus(index: number, event: KeyboardEvent<HTMLButtonElement>) {
        const last = TABS_AGENT.length - 1;
        let destination: number;
        switch (event.key) {
            case "ArrowRight":
                destination = index === last ? 0 : index + 1;
                break;
            case "ArrowLeft":
                destination = index === 0 ? last : index - 1;
                break;
            case "Home":
                destination = 0;
                break;
            case "End":
                destination = last;
                break;
            default:
                return;
        }
        event.preventDefault();
        refs.current[destination]?.focus();
    }

    return (
        <div className="poph-tabs" role="tablist" aria-label={t("agents.tabsLabel")}>
            {TABS_AGENT.map((tab, index) => {
                const selected = tab.id === active;
                return (
                    <button
                        key={tab.id}
                        type="button"
                        role="tab"
                        aria-selected={selected}
                        aria-current={selected ? "page" : undefined}
                        tabIndex={selected ? 0 : -1}
                        className={selected ? "poph-tab poph-tab--active" : "poph-tab"}
                        ref={(no) => {
                            refs.current[index] = no;
                        }}
                        onClick={() => trocar(tab.id)}
                        onKeyDown={(event) => moveFocus(index, event)}
                    >
                        {t(tab.labelKey)}
                    </button>
                );
            })}
        </div>
    );
}

function toneSituation(situation: string): string {
    switch (situation) {
        case "active":
            return "poph-status--active";
        case "inactive":
        case "archived":
            return "poph-status--inactive";
        default:
            return "poph-status--inactive";
    }
}

function labelSituation(situation: string): string {
    switch (situation) {
        case "active":
            return translate("agents.agentStatusActive");
        case "inactive":
            return translate("agents.agentStatusInactive");
        case "archived":
            return translate("agents.agentStatusArchived");
        default:
            return situation;
    }
}

export type HeaderAgentProps = {
    org: string;
    name: string;
    slug?: string;
    situation?: string;
    organization?: string | null;
    description?: ReactNode;
    actions?: ReactNode;
};

export function HeaderAgent({
    org,
    name,
    slug,
    situation,
    organization,
    description,
    actions,
}: HeaderAgentProps) {
    const { translate: t } = useI18n();
    const guard = useGuardChanges();

    return (
        <div className="poph-page__top poph-agent__top">
            <div className="poph-agent__identity">
                <SofaIconButton
                    label={t("agents.backToAgentsLabel")}
                    onClick={() =>
                        guard.tryNavigate(
                            `/orgs/${encodeURIComponent(org)}/agents`,
                        )
                    }
                >
                    <IconArrowLeft aria-hidden="true" />
                </SofaIconButton>
                <div className="poph-agent__text">
                    <p className="poph-agent__context">
                        {organization
                            ? t("agents.agentContextWithOrg", { org: organization })
                            : t("agents.agentContext")}
                    </p>
                    <h1 className="poph-page__title">{name}</h1>
                    <p className="poph-page__description poph-agent__meta">
                        {situation && (
                            <span className={`poph-status ${toneSituation(situation)}`}>
                                <span className="poph-status__point" aria-hidden="true" />
                                {labelSituation(situation)}
                            </span>
                        )}
                        {slug && <span className="poph-mono-muted">{slug}</span>}
                        {description && <span>{description}</span>}
                    </p>
                </div>
            </div>
            {actions && <div className="poph-page__actions">{actions}</div>}
        </div>
    );
}

export type SectionAgentProps = {
    title: string;
    description?: ReactNode;
    actions?: ReactNode;
    children: ReactNode;
};

export function SectionAgent({ title, description, actions, children }: SectionAgentProps) {
    const idTitle = useId();
    return (
        <section className="poph-section poph-agent__section" aria-labelledby={idTitle}>
            <div className="poph-agent__section-header">
                <div className="poph-agent__section-text">
                    <h2 id={idTitle} className="poph-section__title">
                        {title}
                    </h2>
                    {description && <p className="poph-agent__section-help">{description}</p>}
                </div>
                {actions && <div className="poph-agent__section-actions">{actions}</div>}
            </div>
            <div className="poph-section__content">{children}</div>
        </section>
    );
}
