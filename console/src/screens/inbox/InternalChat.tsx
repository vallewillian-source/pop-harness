import { useNavigate, useParams } from "react-router-dom";
import { IconUsers, SofaButton, SofaEmptyState } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import "../../styles/inbox.css";

export function InternalChat() {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { translate: t } = useI18n();

    return (
        <section className="poph-inbox poph-inbox--placeholder">
            <header className="poph-inbox-head">
                <div className="poph-inbox-head__texts">
                    <p className="poph-inbox-head__eyebrow">{t("internal.pageTitle")}</p>
                    <h1 className="poph-inbox-head__title">{t("internal.pageTitle")}</h1>
                    <p className="poph-inbox-head__description">{t("internal.pageDescription")}</p>
                </div>
            </header>
            <div className="poph-inbox-body">
                <SofaEmptyState
                    icon={<IconUsers size={22} aria-hidden="true" />}
                    title={t("internal.placeholderTitle")}
                    description={t("internal.placeholderDescription")}
                    action={
                        <SofaButton
                            variant="secondary"
                            size="sm"
                            onClick={() => navigate(`/orgs/${encodeURIComponent(orgId)}/inbox`)}
                        >
                            {t("internal.placeholderAction")}
                        </SofaButton>
                    }
                />
            </div>
        </section>
    );
}
