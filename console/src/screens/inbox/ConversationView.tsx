import { useNavigate, useParams } from "react-router-dom";
import { SofaButton, SofaEmptyState } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { IconMessage } from "@sofacoding/sofa-ui";
import "../../styles/inbox.css";

export function ConversationView() {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { translate: t } = useI18n();

    return (
        <section className="poph-inbox poph-inbox--placeholder">
            <header className="poph-inbox-head">
                <div className="poph-inbox-head__texts">
                    <p className="poph-inbox-head__eyebrow">{t("inbox.pageTitle")}</p>
                    <h1 className="poph-inbox-head__title">{t("conversation.placeholderTitle")}</h1>
                    <p className="poph-inbox-head__description">
                        {t("conversation.placeholderDescription")}
                    </p>
                </div>
            </header>
            <div className="poph-inbox-body">
                <SofaEmptyState
                    icon={<IconMessage size={22} aria-hidden="true" />}
                    title={t("conversation.placeholderTitle")}
                    description={t("conversation.placeholderDescription")}
                    action={
                        <SofaButton
                            variant="secondary"
                            size="sm"
                            onClick={() => navigate(`/orgs/${encodeURIComponent(orgId)}/inbox`)}
                        >
                            {t("conversation.placeholderAction")}
                        </SofaButton>
                    }
                />
            </div>
        </section>
    );
}
