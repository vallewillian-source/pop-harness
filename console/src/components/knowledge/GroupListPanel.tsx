import { SofaCard, SofaSkeleton, SofaStatusIndicator } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { relativeTime } from "../agents/knowledge/format";
import { AgentChips } from "./AgentChips";
import { shortId, type KnowledgeRow } from "./libraryData";
import { groupStatusKey, groupStatusTone } from "./libraryLabels";

export type GroupListPanelProps = {
    orgId: string;
    rows: KnowledgeRow[];
    selectedId: string | null;
    advanced: boolean;
    onSelect: (id: string) => void;
};

export function GroupListPanel({
    orgId,
    rows,
    selectedId,
    advanced,
    onSelect,
}: GroupListPanelProps) {
    const { translate: t } = useI18n();

    return (
        <SofaCard padding="none" className="poph-klib-panel poph-klib-groups">
            <div className="poph-klib-groups__head">
                <span className="poph-klib-groups__title">
                    {t("library.groupsPanelTitle")} ({rows.length})
                </span>
                <span className="poph-klib-groups__hint">
                    {t("library.groupsPanelHint")}
                </span>
            </div>
            <div
                className="poph-klib-groups__list"
                role="group"
                aria-label={t("library.groupsPanelTitle")}
            >
                {rows.map((row) => {
                    const selected = row.group.id === selectedId;
                    return (
                        <button
                            key={row.group.id}
                            type="button"
                            className={
                                selected
                                    ? "poph-klib-group poph-klib-group--selected"
                                    : "poph-klib-group"
                            }
                            aria-pressed={selected}
                            onClick={() => onSelect(row.group.id)}
                        >
                            <span className="poph-klib-group__top">
                                <span className="poph-klib-group__name">
                                    {row.group.name}
                                </span>
                                {advanced && (
                                    <span className="poph-klib-group__ids">
                                        <span className="poph-klib-group__id">
                                            {shortId(row.group.id)}
                                        </span>
                                        <span className="poph-klib-group__dot">·</span>
                                        <span className="poph-klib-group__version">
                                            v{row.group.version}
                                        </span>
                                    </span>
                                )}
                                <span className="poph-klib-group__time">
                                    {relativeTime(row.group.updated_at, t)}
                                </span>
                            </span>
                            {row.group.description !== "" && (
                                <span className="poph-klib-group__description">
                                    {row.group.description}
                                </span>
                            )}
                            <span className="poph-klib-group__meta">
                                <span className="poph-klib-group__snippets">
                                    {t(
                                        row.snippets === 1
                                            ? "library.summarySnippetsOne"
                                            : "library.summarySnippetsMany",
                                        { count: row.snippets },
                                    )}
                                </span>
                                <AgentChips
                                    orgId={orgId}
                                    agents={row.agents}
                                    max={advanced ? 2 : 3}
                                    quiet
                                />
                                <SofaStatusIndicator
                                    tone={groupStatusTone(row.group.status)}
                                    className="poph-klib-group__status"
                                >
                                    {t(groupStatusKey(row.group.status))}
                                </SofaStatusIndicator>
                            </span>
                        </button>
                    );
                })}
            </div>
        </SofaCard>
    );
}

export function GroupListSkeleton() {
    return (
        <SofaCard padding="none" className="poph-klib-panel poph-klib-groups">
            <div className="poph-klib-groups__head">
                <SofaSkeleton width={168} height={12} radius="4px" />
                <SofaSkeleton width={96} height={10} radius="4px" />
            </div>
            <div className="poph-klib-groups__list">
                {[0, 1, 2, 3, 4].map((key) => (
                    <div key={key} className="poph-klib-group-skeleton">
                        <SofaSkeleton width="45%" height={14} radius="4px" />
                        <SofaSkeleton width="88%" height={10} radius="4px" />
                        <SofaSkeleton width="64%" height={10} radius="4px" />
                    </div>
                ))}
            </div>
        </SofaCard>
    );
}
