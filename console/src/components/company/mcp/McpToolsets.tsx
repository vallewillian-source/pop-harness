import { SofaSwitch, SofaTag } from "@sofacoding/sofa-ui";
import type { McpToolset } from "../../../api/mcp";
import { useI18n } from "../../../i18n";
import type { TranslationKey } from "../../../i18n/catalog";

export type McpToolsetsProps = {
    toolsets: McpToolset[];
    enabled: Record<string, boolean>;
    writes: Record<string, boolean>;
    onToggle: (id: string, value: boolean) => void;
    onToggleWrites: (id: string, value: boolean) => void;
    readOnly: boolean;
};

const TOOLSET_NAME: Record<string, TranslationKey> = {
    org: "company.mcpToolsetOrg",
    platform: "company.mcpToolsetPlatform",
    inbox: "company.mcpToolsetInbox",
    internal: "company.mcpToolsetInternal",
    agents: "company.mcpToolsetAgents",
    agent_testing: "company.mcpToolsetAgentTesting",
    knowledge: "company.mcpToolsetKnowledge",
    catalog: "company.mcpToolsetCatalog",
    team: "company.mcpToolsetTeam",
    channels: "company.mcpToolsetChannels",
    flows: "company.mcpToolsetFlows",
    cases: "company.mcpToolsetCases",
    analytics: "company.mcpToolsetAnalytics",
    events: "company.mcpToolsetEvents",
    access: "company.mcpToolsetAccess",
};

const TOOLSET_DESCRIPTION: Record<string, TranslationKey> = {
    org: "company.mcpToolsetOrgDesc",
    platform: "company.mcpToolsetPlatformDesc",
    inbox: "company.mcpToolsetInboxDesc",
    internal: "company.mcpToolsetInternalDesc",
    agents: "company.mcpToolsetAgentsDesc",
    agent_testing: "company.mcpToolsetAgentTestingDesc",
    knowledge: "company.mcpToolsetKnowledgeDesc",
    catalog: "company.mcpToolsetCatalogDesc",
    team: "company.mcpToolsetTeamDesc",
    channels: "company.mcpToolsetChannelsDesc",
    flows: "company.mcpToolsetFlowsDesc",
    cases: "company.mcpToolsetCasesDesc",
    analytics: "company.mcpToolsetAnalyticsDesc",
    events: "company.mcpToolsetEventsDesc",
    access: "company.mcpToolsetAccessDesc",
};

const FLAG_LABEL: Record<string, TranslationKey> = {
    external: "company.mcpFlagExternal",
    ai_cost: "company.mcpFlagAiCost",
    destructive: "company.mcpFlagDestructive",
};

export function toolsetNameKey(id: string): TranslationKey | undefined {
    return TOOLSET_NAME[id];
}

export function flagLabelKey(flag: string): TranslationKey | undefined {
    return FLAG_LABEL[flag];
}

export function McpToolsets({
    toolsets,
    enabled,
    writes,
    onToggle,
    onToggleWrites,
    readOnly,
}: McpToolsetsProps) {
    const { translate: t } = useI18n();

    return (
        <section
            className="poph-co-panel poph-mcp-panel"
            aria-labelledby="poph-mcp-toolsets"
        >
            <div className="poph-co-panel__head">
                <div>
                    <h2 id="poph-mcp-toolsets" className="poph-co-panel__title">
                        {t("company.mcpToolsetsTitle")}
                    </h2>
                    <p className="poph-co-muted poph-co-panel__subtitle">
                        {t("company.mcpToolsetsBody")}
                    </p>
                </div>
            </div>
            <div className="poph-mcp-toolsets">
                {toolsets.map((toolset) => {
                    const nameKey = TOOLSET_NAME[toolset.id];
                    const descriptionKey = TOOLSET_DESCRIPTION[toolset.id];
                    const name = nameKey === undefined ? toolset.id : t(nameKey);
                    const active = enabled[toolset.id] ?? toolset.enabled;
                    const writesOn = writes[toolset.id] ?? toolset.writes;
                    const writesHintId = `poph-mcp-writes-hint-${toolset.id}`;
                    return (
                        <article
                            key={toolset.id}
                            className="poph-mcp-toolset"
                            data-toolset={toolset.id}
                        >
                            <div className="poph-mcp-toolset__texts">
                                <div className="poph-mcp-toolset__head">
                                    <h3 className="poph-mcp-toolset__name">{name}</h3>
                                    <span className="poph-mcp-toolset__counts">
                                        {t("company.mcpToolsetCounts", {
                                            read: toolset.read_tools,
                                            write: toolset.write_tools,
                                        })}
                                    </span>
                                </div>
                                {descriptionKey !== undefined && (
                                    <p className="poph-co-muted">{t(descriptionKey)}</p>
                                )}
                                {toolset.flags.length > 0 && (
                                    <div className="poph-mcp-toolset__flags">
                                        {toolset.flags.map((flag) => {
                                            const labelKey = FLAG_LABEL[flag];
                                            if (labelKey === undefined) return null;
                                            return (
                                                <SofaTag
                                                    key={flag}
                                                    tier={
                                                        flag === "external" ||
                                                        flag === "destructive"
                                                            ? "strong"
                                                            : "quiet"
                                                    }
                                                >
                                                    {t(labelKey)}
                                                </SofaTag>
                                            );
                                        })}
                                    </div>
                                )}
                            </div>
                            <div className="poph-mcp-toolset__controls">
                                <SofaSwitch
                                    label={
                                        <span className="poph-mcp-sr">
                                            {t("company.mcpToggleToolset", { name })}
                                        </span>
                                    }
                                    checked={active}
                                    disabled={readOnly}
                                    onChange={(event) =>
                                        onToggle(toolset.id, event.target.checked)
                                    }
                                />
                                {active && toolset.write_tools > 0 && (
                                    <div className="poph-mcp-toolset__writes">
                                        <SofaSwitch
                                            className="poph-mcp-toolset__writes-switch"
                                            label={t("company.mcpAllowWrites")}
                                            aria-label={t("company.mcpToggleWrites", { name })}
                                            aria-describedby={writesHintId}
                                            checked={writesOn}
                                            disabled={readOnly}
                                            onChange={(event) =>
                                                onToggleWrites(toolset.id, event.target.checked)
                                            }
                                        />
                                        <p
                                            id={writesHintId}
                                            className="poph-mcp-toolset__writes-hint poph-co-muted"
                                        >
                                            {t("company.mcpWritesHint")}
                                        </p>
                                    </div>
                                )}
                            </div>
                        </article>
                    );
                })}
            </div>
        </section>
    );
}
