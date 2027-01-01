import { SofaTag } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";

export type PersonalTagProps = {
    className?: string;
};

export function PersonalTag({ className }: PersonalTagProps) {
    const { translate: t } = useI18n();
    const classes = ["poph-personal-tag", className ?? ""].filter(Boolean).join(" ");
    return (
        <span
            className={classes}
            role="note"
            aria-label={t("activeContact.personalTagAria")}
            title={t("activeContact.personalTagAria")}
        >
            <span aria-hidden="true">
                <SofaTag tier="default" className="poph-personal-tag__chip">
                    {t("activeContact.personalTag")}
                </SofaTag>
            </span>
        </span>
    );
}
