import { SofaTag } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import type { Agente } from "../../api/agents";
import { agentShortName } from "./catalogData";

export type CatalogAgentChipsProps = {
    agents: Agente[];
    max?: number;
    count?: number;
};

export function CatalogAgentChips({ agents, max = 2, count }: CatalogAgentChipsProps) {
    const { translate: t } = useI18n();

    if (agents.length === 0) {
        return <SofaTag tier="quiet">{t("catalog.noAgents")}</SofaTag>;
    }

    const shown = agents.slice(0, max);
    const hidden = agents.length - shown.length;

    return (
        <span className="poph-cat-chips">
            {shown.map((agent) => (
                <span key={agent.id} className="poph-cat-chip" title={agent.name}>
                    <span className="poph-cat-chip__dot" aria-hidden="true" />
                    {agentShortName(agent.name)}
                </span>
            ))}
            {hidden > 0 && (
                <span className="poph-cat-chip poph-cat-chip--more">
                    +{hidden}
                </span>
            )}
            {count !== undefined && count > 0 && (
                <span className="poph-cat-chips__count">
                    {t("catalog.agentCount", { count })}
                </span>
            )}
        </span>
    );
}
