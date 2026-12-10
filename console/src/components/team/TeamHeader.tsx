import { IconPlus, SofaButton } from "@sofacoding/sofa-ui";
import { useAffordance } from "../../assistant";
import { useI18n } from "../../i18n";
import { PageHeader, PageHeaderButtonLabel } from "../../ui/PageHeader";

export type TeamHeaderProps = {
    total: number;
    onNew: () => void;
};

export function TeamHeader({ total, onNew }: TeamHeaderProps) {
    const { translate: t } = useI18n();

    useAffordance({
        id: "team.invite",
        kind: "button",
        label: t("team.newDepartment"),
        onClick: onNew,
    });

    return (
        <PageHeader
            title={t("shell.navDepartments")}
            count={total}
            countLabel={t(total === 1 ? "team.headerCountOne" : "team.headerCountMany", {
                count: total,
            })}
            actions={
                <SofaButton
                    variant="primary"
                    icon={<IconPlus size={14} aria-hidden="true" />}
                    onClick={onNew}
                >
                    <PageHeaderButtonLabel
                        label={t("team.newDepartment")}
                        short={t("team.newDepartmentShort")}
                    />
                </SofaButton>
            }
        />
    );
}
