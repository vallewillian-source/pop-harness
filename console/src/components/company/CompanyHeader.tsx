import {
    SofaStatusIndicator,
    SofaTabSwitcher,
    SofaTag,
} from "@sofacoding/sofa-ui";
import type { Org } from "../../api/client";
import { useI18n } from "../../i18n";
import { statusLabelKey, statusTone, type CompanyTab } from "./companyData";

export type CompanyHeaderProps = {
    org: Org;
    tab: CompanyTab;
    onChangeTab: (tab: CompanyTab) => void;
    admin: boolean;
};

export function CompanyHeader({ org, tab, onChangeTab, admin }: CompanyHeaderProps) {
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

    return (
        <header className="poph-co-head">
            <div className="poph-co-head__top">
                <div className="poph-co-head__texts">
                    <p className="poph-co-head__eyebrow">
                        {t("company.eyebrow", { org: org.name })}
                    </p>
                    <div className="poph-co-head__titleline">
                        <h1 className="poph-co-head__title">{t("company.pageTitle")}</h1>
                        <SofaTag tier="quiet" className="poph-co-head__slug">
                            {org.slug}
                        </SofaTag>
                        <SofaStatusIndicator tone={statusTone(org.status)}>
                            {t(statusLabelKey(org.status))}
                        </SofaStatusIndicator>
                    </div>
                    <p className="poph-co-head__description">
                        {t("company.description")}
                    </p>
                </div>
            </div>
            <SofaTabSwitcher
                className="poph-co-tabs"
                label={t("company.tabsLabel")}
                value={tab}
                onChange={(value) => onChangeTab(value as CompanyTab)}
                tabs={tabs}
            />
        </header>
    );
}
