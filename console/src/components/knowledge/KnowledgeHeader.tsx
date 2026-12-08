import {
    IconFolder,
    IconPencil,
    IconPlus,
    IconUpload,
    SofaButton,
    SofaMenu,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { PageHeader, PageHeaderButtonLabel } from "../../ui/PageHeader";
import { IconGlobe } from "../shell/icons";

export type KnowledgeHeaderProps = {
    total: number;
    onUpload: () => void;
    onSite: () => void;
    onQuestion: () => void;
    onEmptyGroup: () => void;
};

export function KnowledgeHeader({
    total,
    onUpload,
    onSite,
    onQuestion,
    onEmptyGroup,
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
                <SofaButton variant="primary" icon={<IconPlus size={14} aria-hidden="true" />}>
                    <PageHeaderButtonLabel
                        label={t("library.addKnowledge")}
                        short={t("library.addShort")}
                        menu
                    />
                </SofaButton>
            }
        />
    );

    return (
        <PageHeader
            title={t("shell.navKnowledge")}
            count={total}
            countLabel={t(total === 1 ? "library.headerCountOne" : "library.headerCountMany", {
                count: total,
            })}
            actions={addMenu}
        />
    );
}
