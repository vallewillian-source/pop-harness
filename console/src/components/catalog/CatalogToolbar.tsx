import { SofaFilterSelect, SofaSearchField } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import type { Category } from "../../api/structure";
import type {
    CategoryFilters,
    ProductFilters,
    ProductStatusFilter,
} from "./catalogData";

type Translate = ReturnType<typeof useI18n>["translate"];

function statusOptions(
    advanced: boolean,
    t: Translate,
): Array<{ value: ProductStatusFilter; label: string }> {
    return [
        {
            value: "all",
            label: advanced ? t("catalog.statusAllArchived") : t("catalog.statusAll"),
        },
        { value: "active", label: t("catalog.statusActivePlural") },
        { value: "inactive", label: t("catalog.statusInactivePlural") },
        ...(advanced
            ? [
                  {
                      value: "archived" as ProductStatusFilter,
                      label: t("catalog.statusArchivedPlural"),
                  },
              ]
            : []),
    ];
}

export type CatalogToolbarProps = {
    tab: "products" | "categories";
    advanced: boolean;
    productFilters: ProductFilters;
    categoryFilters: CategoryFilters;
    categories: Category[];
    summary: string;
    compact?: boolean;
    onChangeProduct: (change: Partial<ProductFilters>) => void;
    onChangeCategory: (change: Partial<CategoryFilters>) => void;
};

export function CatalogToolbar({
    tab,
    advanced,
    productFilters,
    categoryFilters,
    categories,
    summary,
    compact = false,
    onChangeProduct,
    onChangeCategory,
}: CatalogToolbarProps) {
    const { translate: t } = useI18n();
    const products = tab === "products";
    const status = products ? productFilters.status : categoryFilters.status;

    return (
        <div className="poph-cat-toolbar">
            <div className="poph-cat-toolbar__left">
                <SofaSearchField
                    label={t(
                        products
                            ? "catalog.productSearchLabel"
                            : "catalog.categorySearchLabel",
                    )}
                    value={products ? productFilters.search : categoryFilters.search}
                    onValueChange={(value) =>
                        products
                            ? onChangeProduct({ search: value })
                            : onChangeCategory({ search: value })
                    }
                    placeholder={t(
                        products
                            ? "catalog.productSearchPlaceholder"
                            : "catalog.categorySearchPlaceholder",
                    )}
                    clearLabel={t("catalog.clearFilters")}
                    size="md"
                    className="poph-cat-toolbar__search"
                />
                {!compact && (
                <SofaFilterSelect
                    label={t("catalog.statusFilter")}
                    value={status}
                    onChange={(value) =>
                        products
                            ? onChangeProduct({ status: value as ProductStatusFilter })
                            : onChangeCategory({ status: value as ProductStatusFilter })
                    }
                    options={statusOptions(advanced, t)}
                />
                )}
                {!compact && products && (
                    <SofaFilterSelect
                        label={t("catalog.categoryFilter")}
                        value={productFilters.category}
                        onChange={(value) => onChangeProduct({ category: value })}
                        options={[
                            { value: "all", label: t("catalog.categoryAll") },
                            ...categories.map((category) => ({
                                value: category.id,
                                label: category.name,
                            })),
                        ]}
                    />
                )}
            </div>
            <div className="poph-cat-toolbar__right">
                <span className="poph-cat-toolbar__summary">{summary}</span>
            </div>
        </div>
    );
}
