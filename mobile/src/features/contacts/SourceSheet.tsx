import { View } from "react-native";
import type { ContactSource } from "@console/api/contacts";
import { useI18n } from "../../i18n";
import {
    IconAddressBook,
    IconCheck,
    IconMessage,
    IconUser,
} from "../../icons";
import { radii, spacing, useTheme } from "../../theme";
import { ListRow, Sheet } from "../../ui";
import { sourceLabel } from "./contactListData";

export type SourceSheetProps = {
    visible: boolean;
    onClose: () => void;
    sources: readonly ContactSource[];
    selected: string | null;
    onSelect: (integrationId: string | null) => void;
    testID?: string;
};

function SourceIcon({ personal, org }: { personal?: boolean; org?: boolean }) {
    const { tokens } = useTheme();
    return (
        <View
            style={{
                width: 32,
                height: 32,
                alignItems: "center",
                justifyContent: "center",
                borderRadius: radii.avatarSm,
                backgroundColor: tokens.popSurfaceHover,
            }}
        >
            {org === true ? (
                <IconAddressBook size={16} color={tokens.popTextSecondary} />
            ) : personal === true ? (
                <IconUser size={16} color={tokens.popTextSecondary} />
            ) : (
                <IconMessage size={16} color={tokens.popTextSecondary} />
            )}
        </View>
    );
}

export function SourceSheet({
    visible,
    onClose,
    sources,
    selected,
    onSelect,
    testID,
}: SourceSheetProps) {
    const { translate: t } = useI18n();
    const { tokens } = useTheme();
    const choose = (integrationId: string | null) => {
        onSelect(integrationId);
        onClose();
    };
    return (
        <Sheet
            visible={visible}
            onClose={onClose}
            title={t("contacts.columnOrigin")}
            closeLabel={t("contacts.back")}
            testID={testID ?? "contacts-source-sheet"}
        >
            <View style={{ gap: spacing.xs }}>
                <ListRow
                    testID="source-option-org"
                    title={t("contacts.orgOption")}
                    leading={<SourceIcon org />}
                    trailing={
                        selected === null ? (
                            <IconCheck size={16} color={tokens.pophAccentInk} />
                        ) : undefined
                    }
                    selected={selected === null}
                    onPress={() => choose(null)}
                />
                {sources.map((source) => {
                    const active = selected === source.integration_id;
                    return (
                        <ListRow
                            key={source.integration_id}
                            testID={`source-option-${source.integration_id}`}
                            title={sourceLabel(source, t("contacts.personalOption"))}
                            leading={<SourceIcon personal={source.personal} />}
                            trailing={
                                active ? (
                                    <IconCheck size={16} color={tokens.pophAccentInk} />
                                ) : undefined
                            }
                            selected={active}
                            onPress={() => choose(source.integration_id)}
                        />
                    );
                })}
            </View>
        </Sheet>
    );
}
