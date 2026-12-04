import { useNavigate } from "react-router-dom";
import { IconBot, IconPlus, SofaButton, SofaCard, SofaEmptyState } from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";
import type { TranslationKey } from "../../../i18n/catalog";

const TEMPLATES: { id: string; title: TranslationKey; description: TranslationKey }[] = [
    {
        id: "clinica",
        title: "assistantsScreen.tplClinic",
        description: "assistantsScreen.tplClinicDescription",
    },
    {
        id: "loja",
        title: "assistantsScreen.tplStore",
        description: "assistantsScreen.tplStoreDescription",
    },
    {
        id: "servicos",
        title: "assistantsScreen.tplServices",
        description: "assistantsScreen.tplServicesDescription",
    },
];

export function AgentsEmpty({ orgId, canCreate = true }: { orgId: string; canCreate?: boolean }) {
    const { translate } = useI18n();
    const navigate = useNavigate();
    const create = () => navigate(`/orgs/${encodeURIComponent(orgId)}/agents/new`);

    return (
        <SofaCard padding="none" className="poph-al-empty">
            <SofaEmptyState
                icon={<IconBot size={22} aria-hidden="true" />}
                title={translate("assistantsScreen.emptyTitle")}
                description={translate("assistantsScreen.emptyDescription")}
                action={
                    canCreate ? (
                        <SofaButton
                            variant="primary"
                            icon={<IconPlus size={14} aria-hidden="true" />}
                            onClick={create}
                        >
                            {translate("assistantsScreen.createFirst")}
                        </SofaButton>
                    ) : undefined
                }
            />
            {canCreate && (
                <div className="poph-al-templates">
                    {TEMPLATES.map((template) => (
                        <SofaCard
                            key={template.id}
                            padding="none"
                            interactive
                            className="poph-al-template"
                            onClick={() =>
                                navigate(
                                    `/orgs/${encodeURIComponent(orgId)}/agents/new?modelo=${template.id}`,
                                )
                            }
                        >
                            <span className="poph-al-template__title">
                                {translate(template.title)}
                            </span>
                            <span className="poph-al-template__description">
                                {translate(template.description)}
                            </span>
                        </SofaCard>
                    ))}
                </div>
            )}
        </SofaCard>
    );
}
