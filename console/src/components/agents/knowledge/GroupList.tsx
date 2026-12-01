import { IconFolder, SofaBanner, SofaButton, SofaCard, SofaEmptyState } from "@sofacoding/sofa-ui";
import type { KnowledgeGroup } from "../../../api/knowledge";
import { useI18n } from "../../../i18n";
import { useConsoleMode } from "../../shell/mode";
import { groupUsageLabel, relativeTime, snippetCountLabel } from "./format";

export type GroupListProps = {
    groups: KnowledgeGroup[];
    otherCount: number;
    selectedId: string | null;
    counts: Record<string, number>;
    agentId: string;
    agentName: string;
    libraryEmpty: boolean;
    onSelect: (id: string) => void;
    onLink: () => void;
    onCreateGroup: () => void;
};

export function GroupList({
    groups,
    otherCount,
    selectedId,
    counts,
    agentId,
    agentName,
    libraryEmpty,
    onSelect,
    onLink,
    onCreateGroup,
}: GroupListProps) {
    const { translate: t } = useI18n();
    const { advanced } = useConsoleMode();
    const now = Date.now();

    const otherLabel =
        otherCount === 1
            ? t("agentKnowledgeTab.otherGroupsOne", { count: otherCount })
            : t("agentKnowledgeTab.otherGroupsMany", { count: otherCount });

    return (
        <SofaCard padding="none" className="poph-knw__groups">
            <div className="poph-knw__groups-inner">
                <p className="poph-knw__groups-label">
                    {t("agentKnowledgeTab.linkedGroups")}
                </p>
                {groups.length === 0 ? (
                    <SofaEmptyState
                        icon={<IconFolder size={20} aria-hidden="true" />}
                        title={t("agentKnowledgeTab.emptyDetailTitle")}
                        description={t("agentKnowledgeTab.emptyDetailBody")}
                        action={
                            <SofaButton
                                variant="primary"
                                size="sm"
                                onClick={libraryEmpty ? onCreateGroup : onLink}
                            >
                                {libraryEmpty
                                    ? t("agentKnowledgeTab.groupCreate")
                                    : t("agentKnowledgeTab.linkGroup")}
                            </SofaButton>
                        }
                    />
                ) : (
                    <div
                        className="poph-knw__group-list"
                        role="group"
                        aria-label={t("agentKnowledgeTab.groupsListLabel")}
                    >
                        {groups.map((group) => {
                            const selected = group.id === selectedId;
                            const count = counts[group.id];
                            const snippets =
                                count === undefined ? "…" : snippetCountLabel(count, t);
                            const usage = groupUsageLabel(group, agentId, agentName, t);
                            return (
                                <button
                                    key={group.id}
                                    type="button"
                                    aria-pressed={selected}
                                    className={
                                        selected
                                            ? "poph-knw__group poph-knw__group--selected"
                                            : "poph-knw__group"
                                    }
                                    onClick={() => onSelect(group.id)}
                                >
                                    <span className="poph-knw__group-top">
                                        <span className="poph-knw__group-name">
                                            {group.name}
                                        </span>
                                        <span className="poph-knw__group-time">
                                            {relativeTime(group.updated_at, t, now)}
                                        </span>
                                    </span>
                                    <span className="poph-knw__group-meta">
                                        {t("agentKnowledgeTab.groupMeta", {
                                            snippets,
                                            usage,
                                        })}
                                    </span>
                                    {advanced && (
                                        <span className="poph-knw__group-advanced">
                                            {t("agentKnowledgeTab.groupMetaAdvanced", {
                                                version: group.version,
                                                id: group.id,
                                            })}
                                        </span>
                                    )}
                                </button>
                            );
                        })}
                    </div>
                )}
                {otherCount > 0 && (
                    <SofaBanner tone="info" title={otherLabel}>
                        {t("agentKnowledgeTab.otherGroupsBody")}
                    </SofaBanner>
                )}
            </div>
        </SofaCard>
    );
}
