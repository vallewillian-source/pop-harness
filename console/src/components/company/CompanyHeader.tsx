import {
    SofaStatusIndicator,
    SofaTabSwitcher,
    SofaTag,
} from "@sofacoding/sofa-ui";
import type { Org } from "../../api/client";
import { useAffordance } from "../../assistant";
import { useI18n } from "../../i18n";
import { PageHeader } from "../../ui/PageHeader";
import {
    visibleCompanyTabs,
    type ExtensionCompanyTab,
} from "../../extensions/registry";
import { statusLabelKey, statusTone } from "./companyData";

export type CompanyHeaderProps = {
    org: Org;
    tab: string;
    onChangeTab: (tab: string) => void;
    admin: boolean;
    advanced: boolean;
    extensionTabs?: readonly ExtensionCompanyTab[];
};

export function CompanyHeader({
    org,
    tab,
    onChangeTab,
    admin,
    advanced,
    extensionTabs = [],
}: CompanyHeaderProps) {
    const { translate: t } = useI18n();
    const extensionEntries = visibleCompanyTabs(extensionTabs, admin).map(
        (extension) => ({
            id: extension.id,
            label: extension.label,
        }),
    );
    const tabs = [
        { id: "data", label: t("company.tabData") },
        { id: "ai", label: t("company.tabAi") },
        ...(admin
            ? [{ id: "access", label: t("company.tabAccess") }]
            : []),
        ...extensionEntries,
        ...(admin ? [{ id: "mcp", label: t("company.tabMcp") }] : []),
        ...(admin
            ? [{ id: "backup", label: t("company.tabBackup") }]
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
        id: "company.tab_mcp",
        kind: "tab",
        label: t("company.tabMcp"),
        active: tab === "mcp",
        visible: admin,
        onClick: () => onChangeTab("mcp"),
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
                    onChange={(value) => onChangeTab(value)}
                    tabs={tabs}
                />
            }
        />
    );
}
