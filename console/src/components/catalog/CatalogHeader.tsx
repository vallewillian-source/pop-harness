import type { ReactNode } from "react";
import { SofaTabSwitcher } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { PageHeader } from "../../ui/PageHeader";

export type CatalogTab = "products" | "categories";

export type CatalogHeaderProps = {
    tab: CatalogTab;
    productCount: number;
    categoryCount: number;
    action: ReactNode;
    onChangeTab: (tab: CatalogTab) => void;
};

export function CatalogHeader({
    tab,
    productCount,
    categoryCount,
    action,
    onChangeTab,
}: CatalogHeaderProps) {
    const { translate: t } = useI18n();

    return (
        <PageHeader
            title={t("shell.navCatalog")}
            actions={action}
            tabs={
                <SofaTabSwitcher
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
            }
        />
    );
}
