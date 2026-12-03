import {
    IconGrid,
    IconList,
    SofaFilterSelect,
    SofaFilterToggle,
    SofaSearchField,
} from "@sofacoding/sofa-ui";
import type { Agente } from "../../api/agents";
import { useI18n } from "../../i18n";
import type {
    KnowledgeRow,
    LibraryFilters,
    StatusFilter,
} from "./libraryData";

export type KnowledgeToolbarProps = {
    filters: LibraryFilters;
    advanced: boolean;
    rows: KnowledgeRow[];
    filtered: KnowledgeRow[];
    agents: Agente[];
    pending: boolean;
    onChange: (change: Partial<LibraryFilters>) => void;
};

function statusOptions(
    advanced: boolean,
    t: ReturnType<typeof useI18n>["translate"],
): Array<{ value: StatusFilter; label: string }> {
    return [
        {
            value: "all",
            label: advanced ? t("library.statusAllArchived") : t("library.statusAll"),
        },
        { value: "active", label: t("library.statusActive") },
        { value: "inactive", label: t("library.statusInactive") },
        ...(advanced
            ? [{ value: "archived" as const, label: t("library.statusArchived") }]
            : []),
    ];
}

export function KnowledgeToolbar({
    filters,
    advanced,
    rows,
    filtered,
    agents,
    pending,
    onChange,
}: KnowledgeToolbarProps) {
    const { translate: t } = useI18n();
    const totalSnippets = rows.reduce((total, row) => total + row.snippets, 0);
    const narrowed = filtered.length !== rows.length;

    const usageOptions = [
        { value: "all", label: t("library.usageAll") },
        ...agents.map((agent) => ({ value: agent.id, label: agent.name })),
        { value: "none", label: t("library.usageNone") },
    ];

    const summary = narrowed
        ? t("library.summaryFiltered", {
              shown: filtered.length,
              total: rows.length,
          })
        : `${t(
              rows.length === 1
                  ? "library.summaryGroupsOne"
                  : "library.summaryGroupsMany",
              { count: rows.length },
          )} · ${t(
              totalSnippets === 1
                  ? "library.summarySnippetsOne"
                  : "library.summarySnippetsMany",
              { count: totalSnippets },
          )}`;

    return (
        <div className="poph-klib-toolbar">
            <div className="poph-klib-toolbar__left">
                <SofaSearchField
                    label={t("library.searchLabel")}
                    value={filters.search}
                    onValueChange={(value) => onChange({ search: value })}
                    placeholder={t("library.searchPlaceholder")}
                    clearLabel={t("library.clearFilters")}
                    size="md"
                    className="poph-klib-toolbar__search"
                />
                <SofaFilterSelect
                    label={t("library.statusFilter")}
                    value={filters.status}
                    onChange={(value) => onChange({ status: value as StatusFilter })}
                    options={statusOptions(advanced, t)}
                />
                <SofaFilterSelect
                    label={t("library.usageFilter")}
                    value={filters.usage}
                    onChange={(value) => onChange({ usage: value })}
                    options={usageOptions}
                />
                <SofaFilterToggle
                    label={t("library.usageNone")}
                    pressed={filters.usage === "none"}
                    onChange={(pressed) =>
                        onChange({ usage: pressed ? "none" : "all" })
                    }
                />
            </div>

            <div className="poph-klib-toolbar__right">
                <span className="poph-klib-toolbar__summary">{summary}</span>
                <span
                    className={
                        pending
                            ? "poph-klib-index-state poph-klib-index-state--pending"
                            : "poph-klib-index-state"
                    }
                >
                    <span className="poph-klib-index-state__dot" aria-hidden="true" />
                    {pending ? t("library.searchPending") : t("library.searchReady")}
                </span>
                <div
                    className="poph-klib-view"
                    role="group"
                    aria-label={t("library.viewLabel")}
                >
                    <button
                        type="button"
                        className={
                            filters.view === "panel"
                                ? "poph-klib-view__btn poph-klib-view__btn--active"
                                : "poph-klib-view__btn"
                        }
                        aria-pressed={filters.view === "panel"}
                        onClick={() => onChange({ view: "panel" })}
                    >
                        <IconGrid size={13} aria-hidden="true" />
                        {t("library.viewPanel")}
                    </button>
                    <button
                        type="button"
                        className={
                            filters.view === "table"
                                ? "poph-klib-view__btn poph-klib-view__btn--active"
                                : "poph-klib-view__btn"
                        }
                        aria-pressed={filters.view === "table"}
                        onClick={() => onChange({ view: "table" })}
                    >
                        <IconList size={13} aria-hidden="true" />
                        {t("library.viewTable")}
                    </button>
                </div>
            </div>
        </div>
    );
}
