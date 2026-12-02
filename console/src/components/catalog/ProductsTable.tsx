import { createColumnHelper } from "@tanstack/react-table";
import {
    IconCopy,
    IconMoreHorizontal,
    IconPencil,
    IconPlus,
    IconTrash,
    SofaButton,
    SofaEmptyState,
    SofaIconButton,
    SofaMenu,
    SofaStatusIndicator,
    SofaTable,
} from "@sofacoding/sofa-ui";
import type { Product } from "../../api/products";
import { useI18n } from "../../i18n";
import { IconArchive } from "../shell/icons";
import { CatalogAgentChips } from "./CatalogAgentChips";
import {
    productPrice,
    shortId,
    statusLabelKey,
    statusTone,
    type ProductRow,
} from "./catalogData";

const column = createColumnHelper<ProductRow>();

export type ProductsTableProps = {
    rows: ProductRow[];
    advanced: boolean;
    footer: string;
    offerSuffix: boolean;
    onOpen: (product: Product) => void;
    onDuplicate: (product: Product) => void;
    onCopy: (product: Product) => void;
    onArchive: (product: Product) => void;
    onDelete: (product: Product) => void;
    onClearFilters: () => void;
};

export function ProductsTable({
    rows,
    advanced,
    footer,
    offerSuffix,
    onOpen,
    onDuplicate,
    onCopy,
    onArchive,
    onDelete,
    onClearFilters,
}: ProductsTableProps) {
    const { translate: t } = useI18n();

    const columns = [
        column.accessor((row) => row.product.name, {
            id: "name",
            header: advanced ? t("catalog.columnProductSlug") : t("catalog.columnProduct"),
            size: 320,
            cell: (info) => {
                const row = info.row.original;
                return (
                    <div className="poph-cat-cell">
                        <span className="poph-cat-cell__title">{row.product.name}</span>
                        {advanced ? (
                            <span className="poph-cat-cell__mono">
                                {row.product.slug} · {shortId(row.product.id)}
                            </span>
                        ) : (
                            (row.product.aliases ?? []).length > 0 && (
                                <span className="poph-cat-cell__muted">
                                    {t("catalog.aliasesLine", {
                                        aliases: row.product.aliases.join(", "),
                                    })}
                                </span>
                            )
                        )}
                    </div>
                );
            },
        }),
        column.accessor((row) => row.category?.name ?? "", {
            id: "category",
            header: t("catalog.columnCategory"),
            size: 130,
            cell: (info) => (
                <span className="poph-cat-text">{info.getValue() || "—"}</span>
            ),
        }),
        column.accessor((row) => productPrice(row.product), {
            id: "price",
            header: t("catalog.columnPrice"),
            size: 150,
            cell: (info) => {
                const product = info.row.original.product;
                return (
                    <div className="poph-cat-cell">
                        <span className="poph-cat-price">{info.getValue()}</span>
                        {product.unit.trim() !== "" && (
                            <span className="poph-cat-cell__muted">{product.unit}</span>
                        )}
                    </div>
                );
            },
        }),
        column.accessor((row) => row.product.status, {
            id: "status",
            header: t("catalog.columnStatus"),
            size: 110,
            cell: (info) => (
                <SofaStatusIndicator tone={statusTone(info.getValue())}>
                    {t(statusLabelKey(info.getValue()))}
                </SofaStatusIndicator>
            ),
        }),
        column.accessor((row) => row.agents.length, {
            id: "agents",
            header: t("catalog.columnOfferedBy"),
            size: 210,
            cell: (info) => {
                const row = info.row.original;
                return (
                    <span className="poph-cat-offer">
                        <CatalogAgentChips agents={row.agents} max={2} />
                        {offerSuffix && row.agents.length > 0 && (
                            <span className="poph-cat-offer__via">
                                {t("catalog.viaCategory", {
                                    category: row.category?.name ?? "—",
                                })}
                            </span>
                        )}
                    </span>
                );
            },
        }),
        ...(advanced
            ? [
                  column.accessor((row) => row.product.version, {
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
                const product = info.row.original.product;
                const archived = product.status === "archived";
                return (
                    <div
                        className="poph-cat-actions"
                        onClick={(event) => event.stopPropagation()}
                    >
                        <SofaButton
                            variant="secondary"
                            size="sm"
                            aria-label={t("catalog.editNamed", { name: product.name })}
                            onClick={() => onOpen(product)}
                        >
                            {t("catalog.edit")}
                        </SofaButton>
                        <SofaMenu
                            label={t("catalog.productActions", { name: product.name })}
                            align="end"
                            items={[
                                {
                                    id: "edit",
                                    label: t("catalog.editProduct"),
                                    icon: <IconPencil size={15} aria-hidden="true" />,
                                    onSelect: () => onOpen(product),
                                },
                                ...(advanced
                                    ? [
                                          {
                                              id: "duplicate",
                                              label: t("catalog.duplicateProduct"),
                                              icon: <IconPlus size={15} aria-hidden="true" />,
                                              onSelect: () => onDuplicate(product),
                                          },
                                          {
                                              id: "copy",
                                              label: t("catalog.copyId", {
                                                  id: shortId(product.id),
                                              }),
                                              icon: <IconCopy size={15} aria-hidden="true" />,
                                              onSelect: () => onCopy(product),
                                          },
                                          {
                                              id: "archive",
                                              label: archived
                                                  ? t("catalog.unarchiveProduct")
                                                  : t("catalog.archiveProduct"),
                                              icon: (
                                                  <IconArchive size={15} aria-hidden="true" />
                                              ),
                                              onSelect: () => onArchive(product),
                                          },
                                      ]
                                    : []),
                                {
                                    id: "delete",
                                    label: t("catalog.deleteProduct"),
                                    icon: <IconTrash size={15} aria-hidden="true" />,
                                    danger: true,
                                    onSelect: () => onDelete(product),
                                },
                            ]}
                            trigger={
                                <SofaIconButton
                                    label={t("catalog.productActions", {
                                        name: product.name,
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
            label={t("catalog.tableProductsLabel")}
            columns={columns}
            data={rows}
            getRowId={(row) => row.product.id}
            onRowClick={(row) => onOpen(row.product)}
            empty={
                <SofaEmptyState
                    title={t("catalog.filteredProductsTitle", { search: "" })}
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
                    {t("catalog.tableHintProducts")}
                </span>
            }
        />
    );
}
