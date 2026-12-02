import {
    IconChevronDown,
    IconFolder,
    IconPencil,
    IconPlus,
    IconUpload,
    SofaButton,
    SofaCountChip,
    SofaMenu,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { IconGlobe } from "../shell/icons";

export type KnowledgeHeaderProps = {
    orgName: string;
    total: number;
    onUpload: () => void;
    onSite: () => void;
    onQuestion: () => void;
    onEmptyGroup: () => void;
    onNewGroup: () => void;
};

export function KnowledgeHeader({
    orgName,
    total,
    onUpload,
    onSite,
    onQuestion,
    onEmptyGroup,
    onNewGroup,
}: KnowledgeHeaderProps) {
    const { translate: t } = useI18n();

    const addMenu = (
        <SofaMenu
            label={t("library.addMenuLabel")}
            align="end"
            items={[
                {
                    id: "upload",
                    label: t("library.addUpload"),
                    icon: <IconUpload size={15} aria-hidden="true" />,
                    onSelect: onUpload,
                },
                {
                    id: "site",
                    label: t("library.addSite"),
                    icon: <IconGlobe size={15} aria-hidden="true" />,
                    onSelect: onSite,
                },
                {
                    id: "question",
                    label: t("library.addQuestion"),
                    icon: <IconPencil size={15} aria-hidden="true" />,
                    onSelect: onQuestion,
                },
                {
                    id: "group",
                    label: t("library.addEmptyGroup"),
                    icon: <IconFolder size={15} aria-hidden="true" />,
                    onSelect: onEmptyGroup,
                },
            ]}
            trigger={
                <SofaButton
                    variant="primary"
                    className="poph-klib-add"
                    icon={<IconPlus size={14} aria-hidden="true" />}
                >
                    <span className="poph-klib-add__wide">{t("library.addKnowledge")}</span>
                    <span className="poph-klib-add__short">{t("library.addShort")}</span>
                    <IconChevronDown size={14} aria-hidden="true" />
                </SofaButton>
            }
        />
    );

    return (
        <header className="poph-klib-head">
            <div className="poph-klib-head__texts">
                <p className="poph-klib-head__eyebrow">
                    {t("library.eyebrow", { org: orgName })}
                </p>
                <div className="poph-klib-head__titleline">
                    <h1 className="poph-klib-head__title">{t("library.pageTitle")}</h1>
                    {total > 0 && (
                        <SofaCountChip className="poph-klib-head__count">
                            {total}
                        </SofaCountChip>
                    )}
                </div>
                <p className="poph-klib-head__description">
                    {t("library.pageDescription")}
                </p>
            </div>
            <div className="poph-klib-head__actions">
                <SofaButton
                    variant="secondary"
                    className="poph-klib-head__group"
                    onClick={onNewGroup}
                >
                    <IconPlus size={14} aria-hidden="true" />
                    {t("library.newGroup")}
                </SofaButton>
                {addMenu}
            </div>
        </header>
    );
}
