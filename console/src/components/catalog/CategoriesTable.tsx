import { createColumnHelper } from "@tanstack/react-table";
import {
    IconCopy,
    IconMoreHorizontal,
    IconPencil,
    IconTrash,
    SofaButton,
    SofaEmptyState,
    SofaIconButton,
    SofaMenu,
    SofaStatusIndicator,
    SofaTable,
} from "@sofacoding/sofa-ui";
import type { Category } from "../../api/structure";
import { useI18n } from "../../i18n";
import { CatalogAgentChips } from "./CatalogAgentChips";
import {
    shortId,
    statusLabelKey,
    statusTone,
    type CategoryRow,
} from "./catalogData";

const column = createColumnHelper<CategoryRow>();

export type CategoriesTableProps = {
    rows: CategoryRow[];
    advanced: boolean;
    footer: string;
    onOpen: (category: Category) => void;
    onCopy: (category: Category) => void;
    onDelete: (category: Category) => void;
    onClearFilters: () => void;
};

export function CategoriesTable({
    rows,
    advanced,
    footer,
    onOpen,
    onCopy,
    onDelete,
    onClearFilters,
}: CategoriesTableProps) {
    const { translate: t } = useI18n();

    const columns = [
        column.accessor((row) => row.category.name, {
            id: "name",
            header: advanced ? t("catalog.columnCategoryId") : t("catalog.columnName"),
            size: 220,
            cell: (info) => {
                const row = info.row.original;
                return (
                    <div className="poph-cat-cell">
                        <span className="poph-cat-cell__title">{row.category.name}</span>
                        {advanced && (
                            <span className="poph-cat-cell__mono">
                                {shortId(row.category.id)}
                            </span>
                        )}
                    </div>
                );
            },
        }),
        column.accessor((row) => row.category.description, {
            id: "description",
            header: t("catalog.columnDescription"),
            size: 330,
            cell: (info) => (
                <span className="poph-cat-text poph-cat-text--wrap">
                    {info.getValue() || "—"}
                </span>
            ),
        }),
        column.accessor((row) => row.products.length, {
            id: "products",
            header: t("catalog.columnProducts"),
            size: 100,
            cell: (info) => (
                <span className="poph-cat-text">
                    {t(
                        info.getValue() === 1
                            ? "catalog.productCountOne"
                            : "catalog.productCountMany",
                        { count: info.getValue() },
                    )}
                </span>
            ),
        }),
        column.accessor((row) => row.agents.length, {
            id: "agents",
            header: t("catalog.columnAgentsUsing"),
            size: 240,
            cell: (info) => (
                <CatalogAgentChips
                    agents={info.row.original.agents}
                    max={2}
                    count={advanced ? info.row.original.explicitAgents : undefined}
                />
            ),
        }),
        column.accessor((row) => row.category.status, {
            id: "status",
            header: t("catalog.columnStatus"),
            size: 110,
            cell: (info) => (
                <SofaStatusIndicator tone={statusTone(info.getValue())}>
                    {t(statusLabelKey(info.getValue()))}
                </SofaStatusIndicator>
            ),
        }),
        ...(advanced
            ? [
                  column.accessor((row) => row.category.version, {
                      id: "version",
                      header: t("catalog.columnVersion"),
                      size: 80,
                      cell: (info) => (
                          <span className="poph-cat-cell__mono">v{info.getValue()}</span>
                      ),
                  }),
              ]
            : []),
        column.display({
            id: "actions",
            header: t("catalog.columnActions"),
            size: 150,
            cell: (info) => {
                const category = info.row.original.category;
                return (
                    <div
                        className="poph-cat-actions"
                        onClick={(event) => event.stopPropagation()}
                    >
                        <SofaButton
                            variant="secondary"
                            size="sm"
                            aria-label={t("catalog.editNamed", { name: category.name })}
                            onClick={() => onOpen(category)}
                        >
                            {t("catalog.edit")}
                        </SofaButton>
                        <SofaMenu
                            label={t("catalog.categoryActions", { name: category.name })}
                            align="end"
                            items={[
                                {
                                    id: "edit",
                                    label: t("catalog.edit"),
                                    icon: <IconPencil size={15} aria-hidden="true" />,
                                    onSelect: () => onOpen(category),
                                },
                                ...(advanced
                                    ? [
                                          {
                                              id: "copy",
                                              label: t("catalog.copyId", {
                                                  id: shortId(category.id),
                                              }),
                                              icon: (
                                                  <IconCopy size={15} aria-hidden="true" />
                                              ),
                                              onSelect: () => onCopy(category),
                                          },
                                      ]
                                    : []),
                                {
                                    id: "delete",
                                    label: t("catalog.deleteCategory"),
                                    icon: <IconTrash size={15} aria-hidden="true" />,
                                    danger: true,
                                    onSelect: () => onDelete(category),
                                },
                            ]}
                            trigger={
                                <SofaIconButton
                                    label={t("catalog.categoryActions", {
                                        name: category.name,
                                    })}
                                    size={32}
                                >
                                    <IconMoreHorizontal size={16} aria-hidden="true" />
                                </SofaIconButton>
                            }
                        />
                    </div>
                );
            },
        }),
    ];

    return (
        <SofaTable
            className="poph-cat-table"
            label={t("catalog.tableCategoriesLabel")}
            columns={columns}
            data={rows}
            getRowId={(row) => row.category.id}
            onRowClick={(row) => onOpen(row.category)}
            empty={
                <SofaEmptyState
                    title={t("catalog.filteredCategoriesTitle", { search: "" })}
                    action={
                        <SofaButton variant="secondary" size="sm" onClick={onClearFilters}>
                            {t("catalog.clearFilters")}
                        </SofaButton>
                    }
                />
            }
            footerMeta={() => footer}
            footer={
                <span className="poph-cat-table__hint">
                    {t("catalog.tableHintCategories")}
                </span>
            }
        />
    );
}
