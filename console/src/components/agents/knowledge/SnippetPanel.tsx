import {
    IconFolder,
    IconPlus,
    IconSearch,
    IconTrash,
    SofaButton,
    SofaCard,
    SofaEmptyState,
    SofaErrorState,
    SofaIconButton,
    SofaSearchField,
    SofaSkeleton,
    SofaTag,
} from "@sofacoding/sofa-ui";
import type { KnowledgeGroup, KnowledgeItem } from "../../../api/knowledge";
import { useI18n } from "../../../i18n";
import { useConsoleMode } from "../../shell/mode";
import { KnowledgeItemIcon } from "../../knowledge/KnowledgeItemIcon";

export type SnippetPanelProps = {
    group: KnowledgeGroup | null;
    items: KnowledgeItem[];
    loading: boolean;
    error: string | null;
    filter: string;
    onFilter: (value: string) => void;
    onRetry: () => void;
    onUnlink: () => void;
    onNew: () => void;
    onEdit: (item: KnowledgeItem) => void;
    onDelete: (item: KnowledgeItem) => void;
    libraryEmpty: boolean;
    onLink: () => void;
    onCreateGroup: () => void;
};

function statusKey(
    status: string,
):
    | "agentKnowledgeTab.statusActive"
    | "agentKnowledgeTab.statusInactive"
    | "agentKnowledgeTab.statusArchived" {
    if (status === "inactive") return "agentKnowledgeTab.statusInactive";
    if (status === "archived") return "agentKnowledgeTab.statusArchived";
    return "agentKnowledgeTab.statusActive";
}

export function SnippetPanel({
    group,
    items,
    loading,
    error,
    filter,
    onFilter,
    onRetry,
    onUnlink,
    onNew,
    onEdit,
    onDelete,
    libraryEmpty,
    onLink,
    onCreateGroup,
}: SnippetPanelProps) {
    const { translate: t } = useI18n();
    const { advanced } = useConsoleMode();

    const term = filter.trim().toLocaleLowerCase();
    const visible =
        term === ""
            ? items
            : items.filter((item) =>
                  `${item.title} ${item.content} ${item.tags.join(" ")}`
                      .toLocaleLowerCase()
                      .includes(term),
              );

    let content;
    if (group === null) {
        content = (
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
        );
    } else if (loading && items.length === 0) {
        content = (
            <div className="poph-knw__snippets" role="status" aria-busy="true">
                <span className="sofa-visually-hidden">
                    {t("agentKnowledgeTab.loadingSnippets")}
                </span>
                <SofaSkeleton height={96} radius="10px" />
                <SofaSkeleton height={96} radius="10px" />
            </div>
        );
    } else if (error !== null) {
        content = (
            <SofaErrorState
                title={t("agentKnowledgeTab.snippetsErrorTitle")}
                description={t("agentKnowledgeTab.snippetsErrorBody")}
                details={error}
                retry={{ label: t("agentKnowledgeTab.retry"), onClick: onRetry }}
            />
        );
    } else if (items.length === 0) {
        content = (
            <SofaEmptyState
                icon={<IconSearch size={20} aria-hidden="true" />}
                title={t("agentKnowledgeTab.snippetsEmptyTitle")}
                description={t("agentKnowledgeTab.snippetsEmptyBody")}
                action={
                    <SofaButton variant="primary" size="sm" onClick={onNew}>
                        {t("agentKnowledgeTab.snippetsCreateFirst")}
                    </SofaButton>
                }
            />
        );
    } else if (visible.length === 0) {
        content = (
            <SofaEmptyState
                icon={<IconSearch size={20} aria-hidden="true" />}
                title={t("agentKnowledgeTab.snippetsFilteredTitle")}
                description={t("agentKnowledgeTab.snippetsFilteredBody")}
                action={
                    <SofaButton variant="secondary" size="sm" onClick={() => onFilter("")}>
                        {t("agentKnowledgeTab.clearFilter")}
                    </SofaButton>
                }
            />
        );
    } else {
        content = (
            <div className="poph-knw__snippets">
                {visible.map((item) => (
                    <article key={item.id} className="poph-knw__snippet">
                        <div className="poph-knw__snippet-top">
                            <div className="poph-knw__snippet-heading">
                                <h3 className="poph-knw__snippet-title">
                                    <button
                                        type="button"
                                        className="poph-knw__snippet-open"
                                        aria-label={t("agentKnowledgeTab.editSnippetLabel", {
                                            title: item.title,
                                        })}
                                        onClick={() => onEdit(item)}
                                    >
                                        <KnowledgeItemIcon item={item} />
                                        <span className="poph-knw__snippet-open-text">
                                            {item.title}
                                        </span>
                                    </button>
                                </h3>
                                {item.tags.map((tag) => (
                                    <SofaTag key={tag} tier="default">
                                        {tag}
                                    </SofaTag>
                                ))}
                            </div>
                            <div className="poph-knw__snippet-actions">
                                <SofaIconButton
                                    label={t("agentKnowledgeTab.deleteSnippetLabel", {
                                        title: item.title,
                                    })}
                                    size={28}
                                    className="poph-knw__icon-danger"
                                    onClick={() => onDelete(item)}
                                >
                                    <IconTrash size={15} aria-hidden="true" />
                                </SofaIconButton>
                            </div>
                        </div>
                        <p className="poph-knw__snippet-content">{item.content}</p>
                        {advanced && (
                            <p className="poph-knw__snippet-advanced">
                                {t("agentKnowledgeTab.snippetMetaAdvanced", {
                                    version: item.version,
                                    position: item.position,
                                    status: t(statusKey(item.status)),
                                })}
                            </p>
                        )}
                    </article>
                ))}
            </div>
        );
    }

    return (
        <SofaCard padding="none" className="poph-knw__detail">
            <div className="poph-knw__detail-inner">
                {group !== null && (
                    <>
                        <div className="poph-knw__detail-head">
                            <div className="poph-knw__detail-titles">
                                <h2 className="poph-knw__detail-title">{group.name}</h2>
                                {group.description !== "" && (
                                    <p className="poph-knw__detail-description">
                                        {group.description}
                                    </p>
                                )}
                            </div>
                            <div className="poph-knw__detail-actions">
                                <SofaButton variant="subtle" size="sm" onClick={onUnlink}>
                                    {t("agentKnowledgeTab.unlink")}
                                </SofaButton>
                                <SofaButton
                                    variant="secondary"
                                    size="sm"
                                    icon={<IconPlus size={14} aria-hidden="true" />}
                                    onClick={onNew}
                                >
                                    {t("agentKnowledgeTab.newSnippet")}
                                </SofaButton>
                            </div>
                        </div>
                        <SofaSearchField
                            className="poph-knw__filter"
                            size="md"
                            label={t("agentKnowledgeTab.filterLabel")}
                            placeholder={t("agentKnowledgeTab.filterPlaceholder")}
                            value={filter}
                            onValueChange={onFilter}
                            clearLabel={t("agentKnowledgeTab.clearFilter")}
                        />
                    </>
                )}
                {content}
            </div>
        </SofaCard>
    );
}
