import type { ReactNode } from "react";
import { Pressable, View } from "react-native";
import type { Department } from "@console/api/structure";
import { useI18n } from "../../i18n";
import { IconCheck } from "../../icons";
import { controlBackground, radii, sizes, spacing, usePlane, useTheme } from "../../theme";
import { AppText, Button, Sheet } from "../../ui";
import {
    INBOX_CHANNELS,
    channelKey,
    type InboxFilters,
    type InboxStatus,
} from "./inboxData";

export type FilterSheetProps = {
    visible: boolean;
    onClose: () => void;
    filters: InboxFilters;
    departments: readonly Department[];
    onChange: (change: Partial<InboxFilters>) => void;
    onClear: () => void;
};

type FilterChoiceProps = {
    label: string;
    selected: boolean;
    testID: string;
    onPress: () => void;
};

function FilterChoice({ label, selected, testID, onPress }: FilterChoiceProps) {
    const { tokens, mode, fontFamilies } = useTheme();
    const plane = usePlane();
    return (
        <Pressable
            testID={testID}
            accessibilityRole="radio"
            accessibilityLabel={label}
            accessibilityState={{ checked: selected }}
            onPress={onPress}
            style={{
                minHeight: sizes.minTapTarget,
                minWidth: sizes.minTapTarget,
                flexDirection: "row",
                alignItems: "center",
                justifyContent: "center",
                gap: spacing.xs,
                paddingHorizontal: spacing.lg,
                borderRadius: radii.button,
                backgroundColor: selected
                    ? tokens.popAccentSoft
                    : controlBackground(plane, mode, "rest"),
            }}
        >
            <AppText
                variant="bodySm"
                style={{
                    color: selected ? tokens.popWarnText : tokens.popTextSecondary,
                    fontFamily: selected
                        ? fontFamilies.sansSemibold
                        : fontFamilies.sansRegular,
                }}
            >
                {label}
            </AppText>
            {selected ? (
                <View testID={`${testID}-check`}>
                    <IconCheck size={14} color={tokens.popWarnText} />
                </View>
            ) : null}
        </Pressable>
    );
}

function FilterSection({
    title,
    children,
}: {
    title: string;
    children: ReactNode;
}) {
    return (
        <View style={{ gap: spacing.sm }}>
            <AppText variant="labelMd" tone="secondary">
                {title}
            </AppText>
            <View
                accessibilityRole="radiogroup"
                accessibilityLabel={title}
                style={{
                    flexDirection: "row",
                    flexWrap: "wrap",
                    gap: spacing.sm,
                }}
            >
                {children}
            </View>
        </View>
    );
}

export function FilterSheet({
    visible,
    onClose,
    filters,
    departments,
    onChange,
    onClear,
}: FilterSheetProps) {
    const { translate: t } = useI18n();
    const { tokens } = useTheme();
    const statusOptions: Array<{ value: InboxStatus; label: string }> = [
        { value: "all", label: t("inbox.filterStatusAll") },
        { value: "open", label: t("inbox.filterStatusOpen") },
        { value: "transferred", label: t("inbox.filterStatusTransferred") },
        { value: "closed", label: t("inbox.filterStatusClosed") },
    ];
    const sortedDepartments = [...departments].sort((left, right) =>
        left.name.localeCompare(right.name),
    );
    return (
        <Sheet
            visible={visible}
            onClose={onClose}
            title={t("inbox.filtersTitle")}
            closeLabel={t("inbox.closeFilters")}
            testID="inbox-filter-sheet"
            footer={
                <>
                    <Button
                        testID="inbox-filter-clear"
                        variant="subtle"
                        size="sm"
                        onPress={onClear}
                    >
                        {t("inbox.clearFilters")}
                    </Button>
                    <Button
                        testID="inbox-filter-apply"
                        variant="primary"
                        size="sm"
                        onPress={onClose}
                    >
                        {t("inbox.applyFilters")}
                    </Button>
                </>
            }
        >
            <FilterSection title={t("inbox.filterChannel")}>
                <FilterChoice
                    testID="filter-channel-all"
                    label={t("inbox.allChannels")}
                    selected={filters.channel === "all"}
                    onPress={() => onChange({ channel: "all" })}
                />
                {INBOX_CHANNELS.map((channel) => {
                    const key = channelKey(channel);
                    return (
                        <FilterChoice
                            key={channel}
                            testID={`filter-channel-${channel}`}
                            label={key === null ? channel : t(key)}
                            selected={filters.channel === channel}
                            onPress={() => onChange({ channel })}
                        />
                    );
                })}
            </FilterSection>
            <FilterSection title={t("inbox.filterDepartment")}>
                <FilterChoice
                    testID="filter-department-all"
                    label={t("inbox.allDepartments")}
                    selected={filters.department === "all"}
                    onPress={() => onChange({ department: "all" })}
                />
                {sortedDepartments.map((department) => (
                    <FilterChoice
                        key={department.id}
                        testID={`filter-department-${department.id}`}
                        label={department.name}
                        selected={filters.department === department.id}
                        onPress={() => onChange({ department: department.id })}
                    />
                ))}
            </FilterSection>
            <FilterSection title={t("inbox.filterStatus")}>
                {statusOptions.map((option) => (
                    <FilterChoice
                        key={option.value}
                        testID={`filter-status-${option.value}`}
                        label={option.label}
                        selected={filters.status === option.value}
                        onPress={() => onChange({ status: option.value })}
                    />
                ))}
            </FilterSection>
            <Pressable
                testID="filter-unread-toggle"
                accessibilityRole="switch"
                accessibilityLabel={t("inbox.filterUnread")}
                accessibilityState={{ checked: filters.unread }}
                onPress={() => onChange({ unread: !filters.unread })}
                style={{
                    minHeight: sizes.minTapTarget,
                    flexDirection: "row",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: spacing.lg,
                }}
            >
                <AppText variant="labelMd" tone="secondary">
                    {t("inbox.filterUnread")}
                </AppText>
                <View
                    style={{
                        width: 40,
                        height: 24,
                        justifyContent: "center",
                        borderRadius: radii.full,
                        backgroundColor: filters.unread
                            ? tokens.pophAccentInk
                            : tokens.popLineStrong,
                    }}
                >
                    <View
                        style={{
                            width: 18,
                            height: 18,
                            borderRadius: radii.full,
                            backgroundColor: filters.unread
                                ? tokens.popSurfaceRaised
                                : tokens.popTextSecondary,
                            marginLeft: filters.unread ? 19 : 3,
                        }}
                    />
                </View>
            </Pressable>
        </Sheet>
    );
}
