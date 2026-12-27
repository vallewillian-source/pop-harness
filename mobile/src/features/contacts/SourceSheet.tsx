import { Pressable, View } from "react-native";
import type { ContactSource } from "@console/api/contacts";
import { sourceChannel } from "./contactListData";
import { useI18n } from "../../i18n";
import { IconAddressBook, IconCheck } from "../../icons";
import { radii, spacing, useTheme } from "../../theme";
import { AppText, Button, ListRow, Sheet } from "../../ui";
import { focusRing, useFocusRing } from "../../ui/focus";
import { ListOriginIcon, useOriginColor } from "./ListOriginIcon";

export type SourceSheetProps = {
    visible: boolean;
    onClose: () => void;
    sources: readonly ContactSource[];
    selected: string | null;
    onSelect: (integrationId: string | null) => void;
    loading?: boolean;
    failed?: boolean;
    onRetry?: () => void;
    testID?: string;
};

function ChannelOption({ source, active, onPress }: {
    source: ContactSource;
    active: boolean;
    onPress: () => void;
}) {
    const { translate: t } = useI18n();
    const { tokens } = useTheme();
    const { keyboardFocused, focusHandlers } = useFocusRing();
    const label = source.personal ? t("contacts.personalOption") : source.label.trim();
    const option = sourceChannel(source, t);
    const color = useOriginColor(option, true);
    return (
        <Pressable
            {...focusHandlers}
            testID={`source-option-${source.integration_id}`}
            accessibilityRole="button"
            accessibilityLabel={option.accessibilityLabel}
            accessibilityState={{ selected: active, disabled: false }}
            onPress={onPress}
            style={({ pressed }) => ({
                flexDirection: "row",
                alignItems: "center",
                padding: spacing.md,
                gap: spacing.md,
                borderRadius: radii.item,
                backgroundColor: pressed || active ? tokens.popSurfaceHover : "transparent",
                ...focusRing(keyboardFocused, tokens),
            })}
        >
            <ListOriginIcon origin={option} size={22} color={color} />
            <View style={{ flex: 1, minWidth: 0, gap: spacing.xs }}>
                <AppText variant="labelMd">{option.identifier}</AppText>
                <AppText variant="bodySm" style={{ color }} numberOfLines={2}>
                    {label === option.identifier ? option.type : option.text}
                </AppText>
                <AppText variant="bodySm" tone="secondary" numberOfLines={2}>{option.owner}</AppText>
                <AppText variant="bodySm" tone="muted">{option.connection}</AppText>
            </View>
            {active && <IconCheck size={18} color={tokens.pophAccentInk} />}
        </Pressable>
    );
}

export function SourceSheet({
    visible, onClose, sources, selected, onSelect, loading, failed, onRetry, testID,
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
            title={t("contacts.chooseSource")}
            closeLabel={t("contacts.closeDialog")}
            testID={testID ?? "contacts-source-sheet"}
        >
            <View style={{ gap: spacing.sm }}>
                <AppText accessibilityRole="header" variant="labelMd" tone="secondary">{t("contacts.organizationGroup")}</AppText>
                <ListRow
                    testID="source-option-org"
                    title={t("contacts.orgOption")}
                    leading={<IconAddressBook size={22} color={tokens.popTextSecondary} />}
                    trailing={selected === null ? <IconCheck size={18} color={tokens.pophAccentInk} /> : undefined}
                    selected={selected === null}
                    onPress={() => choose(null)}
                />
                <AppText accessibilityRole="header" variant="labelMd" tone="secondary" style={{ marginTop: spacing.md }}>
                    {t("contacts.channelsGroup")}
                </AppText>
                {loading ? <AppText tone="muted">{t("contacts.loadingSources")}</AppText> : failed ? (
                    <>
                        <AppText tone="danger">{t("contacts.sourcesError")}</AppText>
                        <Button variant="secondary" onPress={onRetry}>{t("contacts.retry")}</Button>
                    </>
                ) : sources.length === 0 ? <AppText tone="muted">{t("contacts.noOrigins")}</AppText> : sources.map(source => (
                    <ChannelOption
                        key={source.integration_id}
                        source={source}
                        active={selected === source.integration_id}
                        onPress={() => choose(source.integration_id)}
                    />
                ))}
            </View>
        </Sheet>
    );
}
