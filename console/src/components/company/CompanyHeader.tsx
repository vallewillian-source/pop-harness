import {
    SofaStatusIndicator,
    SofaTabSwitcher,
    SofaTag,
} from "@sofacoding/sofa-ui";
import type { Org } from "../../api/client";
import { useAffordance } from "../../assistant";
import { useI18n } from "../../i18n";
import { PageHeader } from "../../ui/PageHeader";
import { statusLabelKey, statusTone, type CompanyTab } from "./companyData";

export type CompanyHeaderProps = {
    org: Org;
    tab: CompanyTab;
    onChangeTab: (tab: CompanyTab) => void;
    admin: boolean;
    /** Advanced mode shows the company slug next to the title. */
    advanced: boolean;
};

export function CompanyHeader({ org, tab, onChangeTab, admin, advanced }: CompanyHeaderProps) {
    const { translate: t } = useI18n();
    const tabs = [
        { id: "data", label: t("company.tabData") },
        { id: "ai", label: t("company.tabAi") },
        ...(admin
            ? [
                  { id: "access", label: t("company.tabAccess") },
                  { id: "backup", label: t("company.tabBackup") },
              ]
            : []),
    ];

    useAffordance({
        id: "company.tab_data",
        kind: "tab",
        label: t("company.tabData"),
        active: tab === "data",
        onClick: () => onChangeTab("data"),
    });

    useAffordance({
        id: "company.tab_ai",
        kind: "tab",
        label: t("company.tabAi"),
        active: tab === "ai",
        onClick: () => onChangeTab("ai"),
    });

    useAffordance({
        id: "company.tab_access",
        kind: "tab",
        label: t("company.tabAccess"),
        active: tab === "access",
        visible: admin,
        onClick: () => onChangeTab("access"),
    });

    useAffordance({
        id: "company.tab_backup",
        kind: "tab",
        label: t("company.tabBackup"),
        active: tab === "backup",
        visible: admin,
        onClick: () => onChangeTab("backup"),
    });

    const inactive = org.status !== "active";
    const meta =
        advanced || inactive ? (
            <>
                {advanced && <SofaTag tier="quiet">{org.slug}</SofaTag>}
                {inactive && (
                    <SofaStatusIndicator tone={statusTone(org.status)}>
                        {t(statusLabelKey(org.status))}
                    </SofaStatusIndicator>
                )}
            </>
        ) : undefined;

    return (
        <PageHeader
            title={t("shell.navCompany")}
            meta={meta}
            tabs={
                <SofaTabSwitcher
                    label={t("company.tabsLabel")}
                    value={tab}
                    onChange={(value) => onChangeTab(value as CompanyTab)}
                    tabs={tabs}
                />
            }
        />
    );
}
