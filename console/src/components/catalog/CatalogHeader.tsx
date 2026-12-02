import type { ReactNode } from "react";
import { SofaCountChip, SofaTabSwitcher } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";

export type CatalogTab = "products" | "categories";

export type CatalogHeaderProps = {
    orgName: string;
    tab: CatalogTab;
    productCount: number;
    categoryCount: number;
    action: ReactNode;
    onChangeTab: (tab: CatalogTab) => void;
};

export function CatalogHeader({
    orgName,
    tab,
    productCount,
    categoryCount,
    action,
    onChangeTab,
}: CatalogHeaderProps) {
    const { translate: t } = useI18n();
    const products = tab === "products";
    const total = products ? productCount : categoryCount;

    return (
        <header className="poph-cat-head">
            <div className="poph-cat-head__top">
                <div className="poph-cat-head__texts">
                    <p className="poph-cat-head__eyebrow">
                        {orgName === ""
                            ? t("catalog.eyebrowFallback")
                            : t("catalog.eyebrow", { org: orgName })}
                    </p>
                    <div className="poph-cat-head__titleline">
                        <h1 className="poph-cat-head__title">{t("catalog.pageTitle")}</h1>
                        {total > 0 && (
                            <SofaCountChip className="poph-cat-head__count">
                                {total}
                            </SofaCountChip>
                        )}
                    </div>
                    <p className="poph-cat-head__description">
                        {products
                            ? t("catalog.productsDescription")
                            : t("catalog.categoriesDescription")}
                    </p>
                </div>
                <div className="poph-cat-head__actions">{action}</div>
            </div>
            <SofaTabSwitcher
                className="poph-cat-tabs"
                label={t("catalog.tabsLabel")}
                value={tab}
                onChange={(value) => onChangeTab(value)}
                tabs={[
                    {
                        id: "products",
                        label:
                            productCount > 0
                                ? `${t("catalog.tabProducts")} ${productCount}`
                                : t("catalog.tabProducts"),
                    },
                    {
                        id: "categories",
                        label:
                            categoryCount > 0
                                ? `${t("catalog.tabCategories")} ${categoryCount}`
                                : t("catalog.tabCategories"),
                    },
                ]}
            />
        </header>
    );
}
