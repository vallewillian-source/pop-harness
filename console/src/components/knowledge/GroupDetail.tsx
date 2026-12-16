import {
    IconCopy,
    IconFolder,
    IconLink,
    IconMoreHorizontal,
    IconPencil,
    IconPlus,
    IconRefresh,
    IconTrash,
    SofaButton,
    SofaCard,
    SofaEmptyState,
    SofaIconButton,
    SofaMenu,
    SofaSearchField,
    SofaStatusIndicator,
    SofaTag,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { IconArchive } from "../shell/icons";
import { relativeTime } from "../agents/knowledge/format";
import { AgentChips } from "./AgentChips";
import { KnowledgeItemIcon } from "./KnowledgeItemIcon";
import {
    shortId,
    visibleSnippets,
    type KnowledgeRow,
    type LibraryFilters,
} from "./libraryData";
import { groupStatusKey, groupStatusTone } from "./libraryLabels";

export type GroupDetailActions = {
    editGroup: () => void;
    newSnippet: () => void;
    manageLinks: () => void;
    editSnippet: (id: string) => void;
    deleteSnippet: (id: string) => void;
    reindexGroup: () => void;
    copyId: () => void;
    archiveGroup: () => void;
    deleteGroup: () => void;
};

export type GroupDetailProps = {
    orgId: string;
    row: KnowledgeRow | null;
    filters: LibraryFilters;
    advanced: boolean;
    actions: GroupDetailActions;
    onSnippetFilter: (value: string) => void;
    onClearSnippetFilter: () => void;
};

export function GroupDetail({
    orgId,
    row,
    filters,
    advanced,
    actions,
    onSnippetFilter,
    onClearSnippetFilter,
}: GroupDetailProps) {
    const { translate: t } = useI18n();

    if (row === null) {
        return (
            <SofaCard padding="none" className="poph-klib-panel poph-klib-detail">
                <SofaEmptyState
                    icon={<IconFolder size={20} aria-hidden="true" />}
                    title={t("library.groupsPanelTitle")}
                    description={t("library.groupsPanelHint")}
                />
            </SofaCard>
        );
    }

    const visible = visibleSnippets(row, filters);
    const archived = row.group.status === "archived";

    const menuItems = [
        {
            id: "edit",
            label: t("library.groupEdit"),
            icon: <IconPencil size={15} aria-hidden="true" />,
            onSelect: actions.editGroup,
        },
        {
            id: "links",
            label: t("library.manageLinks"),
            icon: <IconLink size={15} aria-hidden="true" />,
            onSelect: actions.manageLinks,
        },
        ...(advanced
            ? [
                  {
                      id: "reindex",
                      label: t("library.groupReindex"),
                      icon: <IconRefresh size={15} aria-hidden="true" />,
                      onSelect: actions.reindexGroup,
                  },
                  {
                      id: "copy",
                      label: t("library.groupCopyId"),
                      icon: <IconCopy size={15} aria-hidden="true" />,
                      onSelect: actions.copyId,
                  },
                  {
                      id: "archive",
                      label: archived
                          ? t("library.groupUnarchive")
                          : t("library.groupArchive"),
                      icon: <IconArchive size={15} aria-hidden="true" />,
                      onSelect: actions.archiveGroup,
                  },
              ]
            : []),
        {
            id: "delete",
            label: t("library.groupDelete"),
            icon: <IconTrash size={15} aria-hidden="true" />,
            danger: true,
            onSelect: actions.deleteGroup,
        },
    ];

    return (
        <SofaCard padding="none" className="poph-klib-panel poph-klib-detail">
            <div className="poph-klib-detail__head">
                <div className="poph-klib-detail__titlewrap">
                    <div className="poph-klib-detail__titleline">
                        <h2 className="poph-klib-detail__title">{row.group.name}</h2>
                        <SofaStatusIndicator tone={groupStatusTone(row.group.status)}>
                            {t(groupStatusKey(row.group.status))}
                        </SofaStatusIndicator>
                        {advanced && (
                            <span className="poph-klib-detail__ids" title={row.group.id}>
                                {shortId(row.group.id)} · v{row.group.version}
                            </span>
                        )}
                    </div>
                    {row.group.description !== "" && (
                        <p className="poph-klib-detail__description">
                            {row.group.description}
                        </p>
                    )}
                </div>
                <div className="poph-klib-detail__actions">
                    <SofaButton
                        variant="secondary"
                        size="sm"
                        icon={<IconPencil size={13} aria-hidden="true" />}
                        onClick={actions.editGroup}
                    >
                        {t("knowledge.edit")}
                    </SofaButton>
                    <SofaButton
                        variant="secondary"
                        size="sm"
                        icon={<IconPlus size={13} aria-hidden="true" />}
                        onClick={actions.newSnippet}
                    >
                        {t("library.newSnippet")}
                    </SofaButton>
                    <SofaMenu
                        label={t("library.groupActions", { name: row.group.name })}
                        align="end"
                        items={menuItems}
                        trigger={
                            <SofaIconButton
                                label={t("library.groupActions", {
                                    name: row.group.name,
                                })}
                                size={32}
                            >
                                <IconMoreHorizontal size={16} aria-hidden="true" />
                            </SofaIconButton>
                        }
                    />
                </div>
            </div>

            <div className="poph-klib-detail__usage">
                <span className="poph-klib-detail__usage-label">
                    {t("library.usedBy")}
                </span>
                {row.agents.length === 0 ? (
                    <span className="poph-klib-detail__usage-none">
                        {t("library.usedByNone")}
                    </span>
                ) : (
                    <AgentChips
                        orgId={orgId}
                        agents={row.agents}
                        max={4}
                        linkable
                    />
                )}
                <SofaButton
                    variant="subtle"
                    size="sm"
                    className="poph-klib-detail__manage"
                    icon={<IconLink size={13} aria-hidden="true" />}
                    onClick={actions.manageLinks}
                >
                    {t("library.manageLinks")}
                </SofaButton>
            </div>

            {row.items.length > 0 && (
                <div className="poph-klib-detail__filter">
                    <SofaSearchField
                        label={t("library.filterSnippetsLabel", {
                            group: row.group.name,
                        })}
                        value={filters.snippetFilter}
                        onValueChange={onSnippetFilter}
                        placeholder={t("library.filterSnippets", {
                            group: row.group.name,
                        })}
                        clearLabel={t("library.clearFilters")}
                        size="md"
                        className="poph-klib-detail__search"
                    />
                    <span className="poph-klib-detail__count">
                        {t(
                            visible.length === 1
                                ? "library.showingSnippetsOne"
                                : "library.showingSnippets",
                            {
                                shown: visible.length,
                                total: row.snippets,
                            },
                        )}
                    </span>
                </div>
            )}

            {row.items.length === 0 ? (
                <div className="poph-klib-detail__empty">
                    <SofaEmptyState
                        icon={<IconFolder size={20} aria-hidden="true" />}
                        title={t("library.groupEmptyTitle")}
                        description={t("library.groupEmptyBody")}
                        action={
                            <SofaButton variant="primary" size="sm" onClick={actions.newSnippet}>
                                {t("library.groupEmptyAction")}
                            </SofaButton>
                        }
                    />
                </div>
            ) : visible.length === 0 ? (
                <div className="poph-klib-detail__empty">
                    <SofaEmptyState
                        title={t("library.groupSnippetsEmpty")}
                        action={
                            <SofaButton
                                variant="secondary"
                                size="sm"
                                onClick={onClearSnippetFilter}
                            >
                                {t("library.clearFilters")}
                            </SofaButton>
                        }
                    />
                </div>
            ) : (
                <ul className="poph-klib-items">
                    {visible.map((item) => (
                        <li key={item.id} className="poph-klib-item">
                            <div className="poph-klib-item__head">
                                {advanced && (
                                    <span className="poph-klib-item__order">
                                        {t("library.snippetOrder", {
                                            position: item.position + 1,
                                        })}
                                    </span>
                                )}
                                <h3 className="poph-klib-item__title">
                                    <button
                                        type="button"
                                        className="poph-klib-item__open"
                                        onClick={() => actions.editSnippet(item.id)}
                                    >
                                        <KnowledgeItemIcon item={item} />
                                        <span className="poph-klib-item__open-text">
                                            {item.title}
                                        </span>
                                    </button>
                                </h3>
                                {item.status !== "active" && (
                                    <SofaTag tier="quiet">
                                        {item.status === "archived"
                                            ? t("library.groupStatusArchived")
                                            : t("library.groupStatusInactive")}
                                    </SofaTag>
                                )}
                                {advanced &&
                                    item.tags.map((tag) => (
                                        <SofaTag key={tag} tier="quiet">
                                            {tag}
                                        </SofaTag>
                                    ))}
                                <span className="poph-klib-item__actions">
                                    <SofaIconButton
                                        label={t("library.snippetEdit", {
                                            title: item.title,
                                        })}
                                        size={28}
                                        onClick={() => actions.editSnippet(item.id)}
                                    >
                                        <IconPencil size={14} aria-hidden="true" />
                                    </SofaIconButton>
                                    <SofaIconButton
                                        label={t("library.snippetDelete", {
                                            title: item.title,
                                        })}
                                        size={28}
                                        variant="danger"
                                        onClick={() => actions.deleteSnippet(item.id)}
                                    >
                                        <IconTrash size={14} aria-hidden="true" />
                                    </SofaIconButton>
                                </span>
                            </div>
                            <p className="poph-klib-item__content">{item.content}</p>
                            <p className="poph-klib-item__meta">
                                {advanced ? (
                                    <>
                                        <span title={item.id}>{shortId(item.id)}</span>
                                        <span>
                                            {t("library.snippetChars", {
                                                count: item.content.length,
                                                limit: 1000,
                                                version: item.version,
                                                when: relativeTime(item.updated_at, t),
                                            })}
                                        </span>
                                    </>
                                ) : (
                                    t("library.groupUpdated", {
                                        when: relativeTime(item.updated_at, t),
                                    })
                                )}
                            </p>
                        </li>
                    ))}
                </ul>
            )}
        </SofaCard>
    );
}

export function GroupDetailSkeleton() {
    return (
        <SofaCard padding="none" className="poph-klib-panel poph-klib-detail">
            <div className="poph-klib-detail__head">
                <div className="poph-klib-detail__titlewrap">
                    <div className="poph-klib-skeleton-line poph-klib-skeleton-line--title" />
                    <div className="poph-klib-skeleton-line poph-klib-skeleton-line--body" />
                </div>
            </div>
            <div className="poph-klib-detail__filter">
                <div className="poph-klib-skeleton-line poph-klib-skeleton-line--search" />
            </div>
            <div className="poph-klib-items">
                {[0, 1, 2].map((key) => (
                    <div key={key} className="poph-klib-item">
                        <div className="poph-klib-skeleton-line poph-klib-skeleton-line--title" />
                        <div className="poph-klib-skeleton-line poph-klib-skeleton-line--body" />
                        <div className="poph-klib-skeleton-line poph-klib-skeleton-line--meta" />
                    </div>
                ))}
            </div>
        </SofaCard>
    );
}
