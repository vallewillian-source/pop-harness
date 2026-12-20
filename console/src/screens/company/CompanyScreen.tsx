import { useCallback, useEffect, useState } from "react";
import { Navigate, useNavigate, useParams } from "react-router-dom";
import { SofaButton, SofaCard, SofaErrorState, SofaSkeleton } from "@sofacoding/sofa-ui";
import type { Org } from "../../api/client";
import { getOrg } from "../../api/orgs";
import { useI18n } from "../../i18n";
import { useConsoleMode } from "../../components/shell/mode";
import { useSession } from "../../session/Session";
import { useExtensions } from "../../extensions/registry";
import { CompanyHeader } from "../../components/company/CompanyHeader";
import { CompanyDataTab } from "../../components/company/CompanyDataTab";
import { CompanyAiTab } from "../../components/company/CompanyAiTab";
import { CompanyAccessTab } from "../../components/company/CompanyAccessTab";
import { CompanyMcpTab } from "../../components/company/CompanyMcpTab";
import { CompanyBackupTab } from "../../components/company/CompanyBackupTab";
import type { CompanyTab } from "../../components/company/companyData";
import "../../styles/company.css";

const TAB_SEGMENT: Record<CompanyTab, string> = {
    data: "dados",
    ai: "ia",
    access: "acesso",
    mcp: "mcp",
    backup: "backup",
};

export function CompanyScreen({
    tab,
    extensionTab,
}: {
    tab: CompanyTab;
    extensionTab?: string;
}) {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { translate: t } = useI18n();
    const { advanced } = useConsoleMode();
    const { reloadOrgs, canAdmin, canWrite } = useSession();
    const { companyTabs } = useExtensions();

    const [org, setOrg] = useState<Org | null>(null);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<string | null>(null);

    const load = useCallback(async () => {
        setLoading(true);
        setError(null);
        try {
            setOrg(await getOrg(orgId));
        } catch (failure) {
            setOrg(null);
            setError(
                failure instanceof Error && failure.message !== ""
                    ? failure.message
                    : t("company.loadErrorBody"),
            );
        } finally {
            setLoading(false);
        }
    }, [orgId, t]);

    useEffect(() => {
        void load();
    }, [load]);

    const changeTab = (next: string) => {
        const segment = (TAB_SEGMENT as Record<string, string>)[next];
        navigate(
            `/orgs/${encodeURIComponent(orgId)}/empresa/${
                segment ?? encodeURIComponent(next)
            }`,
        );
    };

    const onSaved = (saved: Org) => {
        setOrg(saved);
        void reloadOrgs();
    };

    const onDeleted = () => {
        void reloadOrgs();
        navigate("/orgs", { replace: true });
    };

    const extension =
        extensionTab === undefined
            ? undefined
            : companyTabs.find((candidate) => candidate.id === extensionTab);
    const activeTab = extensionTab ?? tab;

    if (loading && org === null) {
        return (
            <main className="poph-co">
                <div className="poph-co-loading" aria-busy="true" aria-label={t("company.loading")}>
                    <SofaSkeleton width={260} height={28} />
                    <SofaSkeleton lines={6} />
                </div>
            </main>
        );
    }

    if (error !== null || org === null) {
        return (
            <main className="poph-co">
                <SofaCard className="poph-co-state">
                    <SofaErrorState
                        title={t("company.loadErrorTitle")}
                        description={error ?? t("company.loadErrorBody")}
                        action={
                            <>
                                <SofaButton variant="primary" onClick={() => void load()}>
                                    {t("company.retry")}
                                </SofaButton>
                                <SofaButton
                                    variant="secondary"
                                    onClick={() =>
                                        navigate(
                                            `/orgs/${encodeURIComponent(orgId)}/inicio`,
                                        )
                                    }
                                >
                                    {t("company.backHome")}
                                </SofaButton>
                            </>
                        }
                    />
                </SofaCard>
            </main>
        );
    }

    if (extensionTab !== undefined && extension === undefined) {
        return <Navigate to={`/orgs/${encodeURIComponent(orgId)}/inicio`} replace />;
    }

    return (
        <main className="poph-co">
            <CompanyHeader
                org={org}
                tab={activeTab}
                onChangeTab={changeTab}
                admin={canAdmin}
                advanced={advanced}
                extensionTabs={companyTabs}
            />
            {extensionTab === undefined && tab === "data" && (
                <CompanyDataTab
                    org={org}
                    advanced={advanced}
                    readOnly={!canWrite}
                    onSaved={onSaved}
                    onDeleted={onDeleted}
                />
            )}
            {extensionTab === undefined && tab === "ai" && (
                <CompanyAiTab org={org} advanced={advanced} />
            )}
            {extensionTab === undefined && tab === "access" && (
                <CompanyAccessTab org={org} advanced={advanced} />
            )}
            {extensionTab === undefined && tab === "mcp" && <CompanyMcpTab org={org} />}
            {extensionTab === undefined && tab === "backup" && (
                <CompanyBackupTab org={org} />
            )}
            {extension !== undefined && <>{extension.element}</>}
        </main>
    );
}
