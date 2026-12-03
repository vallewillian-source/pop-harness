import { Link } from "react-router-dom";
import { SofaTag } from "@sofacoding/sofa-ui";
import type { Agente } from "../../api/agents";
import { useI18n } from "../../i18n";
import { agentShortName } from "./libraryData";

export type AgentChipsProps = {
    orgId: string;
    agents: Agente[];
    max: number;
    linkable?: boolean;
    quiet?: boolean;
};

export function AgentChips({
    orgId,
    agents,
    max,
    linkable = false,
    quiet = false,
}: AgentChipsProps) {
    const { translate: t } = useI18n();

    if (agents.length === 0) {
        return <SofaTag tier="quiet">{t("library.groupNoUsage")}</SofaTag>;
    }

    const shown = agents.slice(0, max);
    const hidden = agents.length - shown.length;

    return (
        <span className={quiet ? "poph-klib-chips poph-klib-chips--quiet" : "poph-klib-chips"}>
            {shown.map((agent) =>
                linkable ? (
                    <Link
                        key={agent.id}
                        className="poph-klib-chip poph-klib-chip--link"
                        to={`/orgs/${encodeURIComponent(orgId)}/agents/${encodeURIComponent(agent.id)}/knowledge-base`}
                        title={agent.name}
                    >
                        <span className="poph-klib-chip__dot" aria-hidden="true" />
                        {agentShortName(agent.name)}
                    </Link>
                ) : (
                    <span key={agent.id} className="poph-klib-chip" title={agent.name}>
                        <span className="poph-klib-chip__dot" aria-hidden="true" />
                        {agentShortName(agent.name)}
                    </span>
                ),
            )}
            {hidden > 0 && (
                <span className="poph-klib-chip poph-klib-chip--more">
                    {t("library.groupMoreAgents", { count: hidden })}
                </span>
            )}
        </span>
    );
}
