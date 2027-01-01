import { useI18n } from "../../i18n";
import { Tag } from "../../ui";

export type PersonalTagProps = {
    testID?: string;
    compact?: boolean;
};

export function PersonalTag({ testID, compact = false }: PersonalTagProps) {
    const { translate: t } = useI18n();
    return (
        <Tag
            testID={testID}
            tier="quiet"
            style={compact ? { height: 16, paddingHorizontal: 4 } : undefined}
            textStyle={
                compact ? { fontSize: 9, lineHeight: 12, letterSpacing: 0.3 } : undefined
            }
            accessibilityLabel={t("activeContact.personalTagAria")}
        >
            {t("activeContact.personalTag")}
        </Tag>
    );
}
