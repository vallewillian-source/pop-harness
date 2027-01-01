import { View } from "react-native";
import type { ActiveContactListItem } from "@console/api/activeContact";
import type { UseActiveContactResult } from "@console/contacts/useActiveContact";
import { useI18n } from "../../i18n";
import {
    IconChevronDown,
    IconChevronRight,
    IconChevronUp,
    IconPhone,
    IconPlus,
    IconSearch,
} from "../../icons";
import { radii, sizes, spacing, useTheme } from "../../theme";
import { AppText, Avatar, Button, EmptyState, ListRow, Skeleton, TextField } from "../../ui";
import {
    filterPeople,
    formatPhoneDisplay,
    resultCountText,
    sectionHeading,
    type ActiveContactPerson,
    type PhoneQueryOption,
} from "./activeContactView";

export type ActiveContactPickerProps = {
    active: UseActiveContactResult;
    people: readonly ActiveContactPerson[];
    phoneOption: PhoneQueryOption | null;
    showHint: boolean;
    colleagueOnly?: boolean;
    onSelectPerson: (person: ActiveContactPerson) => void;
    onSelectItem: (item: ActiveContactListItem) => void;
    onSelectNewNumber: () => void;
    onSelectPhoneOption: () => void;
};

function PickerSkeletonRow({ testID }: { testID: string }) {
    return (
        <View
            testID={testID}
            style={{
                minHeight: 48,
                flexDirection: "row",
                alignItems: "center",
                gap: spacing.md,
                paddingHorizontal: spacing.xs,
            }}
        >
            <Skeleton width={30} height={30} radius="avatar" />
            <View style={{ flex: 1, gap: spacing.sm }}>
                <Skeleton width={140} height={12} />
                <Skeleton width={90} height={10} />
            </View>
        </View>
    );
}

function PickerFooter({
    active,
    count,
    showLoadMore = true,
}: {
    active: UseActiveContactResult;
    count: number;
    showLoadMore?: boolean;
}) {
    const { translate: t } = useI18n();
    const { tokens } = useTheme();
    return (
        <View
            style={{
                flexDirection: "row",
                alignItems: "center",
                justifyContent: "space-between",
                flexWrap: "wrap",
                gap: spacing.md,
                paddingHorizontal: spacing.xs,
                paddingTop: spacing.xs,
            }}
        >
            <AppText
                testID="active-contact-picker-count"
                role="status"
                accessibilityLiveRegion="polite"
                variant="monoBody"
                style={{ fontSize: 11, lineHeight: 14, color: tokens.popTextMuted }}
            >
                {resultCountText(t, count)}
            </AppText>
            {showLoadMore && active.hasMore ? (
                <Button
                    testID="active-contact-picker-load-more"
                    variant="secondary"
                    size="sm"
                    loading={active.loadingMore}
                    disabled={active.loadingMore}
                    onPress={() => active.loadMore()}
                >
                    {t("activeContact.loadMore")}
                </Button>
            ) : null}
        </View>
    );
}

function TileIcon({ icon }: { icon: "phone" | "plus" }) {
    const { tokens } = useTheme();
    return (
        <View
            style={{
                width: 30,
                height: 30,
                alignItems: "center",
                justifyContent: "center",
                borderRadius: radii.control,
                backgroundColor: tokens.popSurfaceHover,
            }}
        >
            {icon === "phone" ? (
                <IconPhone size={15} color={tokens.popTextSecondary} />
            ) : (
                <IconPlus size={15} color={tokens.popTextSecondary} />
            )}
        </View>
    );
}

export function ActiveContactPicker({
    active,
    people,
    phoneOption,
    showHint,
    colleagueOnly = false,
    onSelectPerson,
    onSelectItem,
    onSelectNewNumber,
    onSelectPhoneOption,
}: ActiveContactPickerProps) {
    const { translate: t } = useI18n();
    const { tokens } = useTheme();
    const panelStyle = {
        gap: spacing.xs,
        padding: spacing.sm,
        borderRadius: radii.button,
        backgroundColor: tokens.popSurfaceGlass,
    };
    const peopleMatches = filterPeople(people, active.query);
    const sections = colleagueOnly ? [] : active.sections;
    const itemCount = sections.reduce((total, section) => total + section.items.length, 0);
    const hasRows =
        peopleMatches.length > 0 ||
        (!colleagueOnly && (phoneOption !== null || itemCount > 0));

    let panel;
    if (!colleagueOnly && active.searchStatus === "loading") {
        panel = (
            <View
                testID="active-contact-picker"
                accessibilityState={{ busy: true }}
                style={panelStyle}
            >
                {[0, 1, 2].map((index) => (
                    <PickerSkeletonRow
                        key={index}
                        testID={`active-contact-picker-skeleton-${index}`}
                    />
                ))}
                <View
                    testID="active-contact-picker-status"
                    role="status"
                    accessibilityLiveRegion="polite"
                    style={{
                        minHeight: sizes.minTapTarget,
                        flexDirection: "row",
                        alignItems: "center",
                        paddingHorizontal: spacing.md,
                    }}
                >
                    <AppText variant="bodySm" tone="secondary">
                        {t("activeContact.loading")}
                    </AppText>
                </View>
            </View>
        );
    } else if (!colleagueOnly && active.searchStatus === "error") {
        panel = (
            <View testID="active-contact-picker" style={panelStyle}>
                <EmptyState
                    testID="active-contact-picker-error"
                    tone="error"
                    title={t("activeContact.errorTitle")}
                    description={t("activeContact.errorBody")}
                    action={
                        <Button
                            testID="active-contact-picker-retry"
                            variant="secondary"
                            size="sm"
                            onPress={active.retrySearch}
                        >
                            {t("activeContact.errorRetry")}
                        </Button>
                    }
                />
            </View>
        );
    } else if (!hasRows) {
        panel = (
            <View testID="active-contact-picker" style={panelStyle}>
                <EmptyState
                    testID="active-contact-picker-empty"
                    icon={<IconSearch size={22} />}
                    title={t(colleagueOnly ? "internal.membersEmpty" : "activeContact.emptyTitle")}
                    description={colleagueOnly ? undefined : t("activeContact.emptyBody")}
                    action={
                        colleagueOnly ? undefined : (
                            <Button
                                testID="active-contact-picker-empty-action"
                                variant="secondary"
                                size="sm"
                                onPress={onSelectNewNumber}
                            >
                                {t("activeContact.emptyAction")}
                            </Button>
                        )
                    }
                />
                {colleagueOnly ? null : <PickerFooter active={active} count={0} />}
            </View>
        );
    } else {
        panel = (
            <View testID="active-contact-picker" style={panelStyle}>
                {phoneOption === null || colleagueOnly ? null : (
                    <ListRow
                        testID="active-contact-picker-phone-option"
                        title={t("activeContact.usePhone", { phone: phoneOption.display })}
                        description={t("activeContact.phoneQueryHint")}
                        leading={<TileIcon icon="phone" />}
                        trailing={
                            <IconChevronRight size={16} color={tokens.popTextMuted} />
                        }
                        onPress={onSelectPhoneOption}
                    />
                )}
                {peopleMatches.length === 0 ? null : (
                    <View style={{ gap: spacing.xs }}>
                        <AppText
                            testID="active-contact-picker-group-team"
                            variant="labelCaps"
                            tone="muted"
                            style={{ paddingHorizontal: spacing.md, paddingTop: spacing.sm }}
                        >
                            {t("activeContact.sectionTeam")}
                        </AppText>
                        {peopleMatches.map((person) => (
                            <ListRow
                                key={person.actorId}
                                testID={`active-contact-picker-person-${person.actorId}`}
                                title={person.name}
                                description={person.subtitle ?? undefined}
                                leading={
                                    <Avatar
                                        name={person.name}
                                        size={30}
                                        ringColor={tokens.popIdentityMembers}
                                    />
                                }
                                onPress={() => onSelectPerson(person)}
                            />
                        ))}
                    </View>
                )}
                {sections.map((section) =>
                    section.items.length === 0 ? null : (
                        <View key={section.source} style={{ gap: spacing.xs }}>
                            <AppText
                                testID={`active-contact-picker-group-${section.source}`}
                                variant="labelCaps"
                                tone="muted"
                                style={{
                                    paddingHorizontal: spacing.md,
                                    paddingTop: spacing.sm,
                                }}
                            >
                                {sectionHeading(t, section.source, section.label)}
                            </AppText>
                            {section.items.map((item) => {
                                const meta =
                                    formatPhoneDisplay(item.phone) ??
                                    (item.origins.length === 0
                                        ? undefined
                                        : item.origins.map((origin) => origin.label).join(" · "));
                                return (
                                    <ListRow
                                        key={`${item.target.kind}:${item.target.id}`}
                                        testID={`active-contact-picker-item-${item.target.kind}-${item.target.id}`}
                                        title={item.name}
                                        description={meta}
                                        leading={<Avatar name={item.name} size={30} />}
                                        onPress={() => onSelectItem(item)}
                                    />
                                );
                            })}
                        </View>
                    ),
                )}
                {phoneOption === null && !colleagueOnly ? (
                    <ListRow
                        testID="active-contact-picker-new-number"
                        title={t("activeContact.useNewNumber")}
                        description={t("activeContact.useNewNumberHint")}
                        leading={<TileIcon icon="plus" />}
                        trailing={
                            <IconChevronRight size={16} color={tokens.popTextMuted} />
                        }
                        onPress={onSelectNewNumber}
                    />
                ) : null}
                <PickerFooter
                    active={active}
                    count={
                        peopleMatches.length +
                        itemCount +
                        (phoneOption === null || colleagueOnly ? 0 : 1)
                    }
                    showLoadMore={!colleagueOnly}
                />
                {colleagueOnly || active.moreError === null ? null : (
                    <View
                        role="alert"
                        accessibilityLiveRegion="polite"
                        style={{
                            flexDirection: "row",
                            alignItems: "center",
                            gap: spacing.md,
                            paddingHorizontal: spacing.xs,
                        }}
                    >
                        <AppText variant="bodySm" tone="danger" style={{ flex: 1 }}>
                            {t("activeContact.errorBody")}
                        </AppText>
                        <Button
                            testID="active-contact-picker-load-more-retry"
                            variant="secondary"
                            size="sm"
                            onPress={() => active.loadMore()}
                        >
                            {t("activeContact.errorRetry")}
                        </Button>
                    </View>
                )}
            </View>
        );
    }

    return (
        <>
            <TextField
                testID="active-contact-target-search"
                hideLabel
                label={t("activeContact.fieldTarget")}
                value={active.query}
                onChangeText={active.setQuery}
                placeholder={t("activeContact.targetPlaceholder")}
                leftIcon={<IconSearch size={16} />}
                rightSlot={
                    <View style={{ alignItems: "center", justifyContent: "center" }}>
                        <IconChevronUp size={11} color={tokens.popTextMuted} />
                        <IconChevronDown size={11} color={tokens.popTextMuted} />
                    </View>
                }
                autoCapitalize="none"
                returnKeyType="search"
                accessibilityLabel={t("activeContact.fieldTarget")}
            />
            {panel}
            {showHint ? (
                <AppText testID="active-contact-target-hint" variant="bodySm" tone="muted">
                    {t("activeContact.targetHint")}
                </AppText>
            ) : null}
        </>
    );
}
