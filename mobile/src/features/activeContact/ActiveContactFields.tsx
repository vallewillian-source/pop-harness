import type { ReactNode } from "react";
import { Pressable, View, useWindowDimensions } from "react-native";
import type {
    ActiveContactChannel,
    ActiveContactDepartment,
} from "@console/api/activeContact";
import type { ActiveContactDestinationChoice } from "@console/contacts/activeContactState";
import {
    PHONE_COUNTRIES,
    type PhoneCountry,
} from "@console/contacts/phoneCountries";
import { useI18n } from "../../i18n";
import {
    IconChevronDown,
    IconChevronUp,
    IconMessage,
    IconPhone,
} from "../../icons";
import {
    controlBackground,
    radii,
    sizes,
    spacing,
    usePlane,
    useTheme,
} from "../../theme";
import {
    AppText,
    Avatar,
    Button,
    DepartmentSeal,
    ListRow,
    SelectionMark,
    Skeleton,
    TextField,
} from "../../ui";
import { focusRing, useFocusRing } from "../../ui/focus";

type SelectBoxProps = {
    testID: string;
    label: string;
    value: string;
    open: boolean;
    onPress: () => void;
    leading?: ReactNode;
    style?: { width?: number; flex?: number };
};

function SelectBox({ testID, label, value, open, onPress, leading, style }: SelectBoxProps) {
    const { tokens, mode } = useTheme();
    const plane = usePlane();
    const { keyboardFocused, focusHandlers } = useFocusRing();
    return (
        <Pressable
            testID={testID}
            accessibilityRole="button"
            accessibilityLabel={label}
            accessibilityState={{ expanded: open }}
            aria-expanded={open}
            onPress={onPress}
            onPressIn={focusHandlers.onPointerDown}
            onFocus={focusHandlers.onFocus}
            onBlur={focusHandlers.onBlur}
            style={({ pressed }) => [
                {
                    minHeight: sizes.minTapTarget,
                    minWidth: sizes.minTapTarget,
                    flexDirection: "row",
                    alignItems: "center",
                    gap: spacing.sm,
                    paddingHorizontal: spacing.lg,
                    borderRadius: radii.button,
                    backgroundColor: controlBackground(
                        plane,
                        mode,
                        open || pressed ? "active" : "rest",
                    ),
                },
                style,
                focusRing(keyboardFocused, tokens),
            ]}
        >
            {leading}
            <AppText
                variant="bodyMd"
                tone="primary"
                numberOfLines={1}
                style={{ flex: 1, minWidth: 0 }}
            >
                {value}
            </AppText>
            {open ? (
                <IconChevronUp size={16} color={tokens.popTextMuted} />
            ) : (
                <IconChevronDown size={16} color={tokens.popTextMuted} />
            )}
        </Pressable>
    );
}

function OptionPanel({ testID, children }: { testID: string; children: ReactNode }) {
    const { tokens } = useTheme();
    return (
        <View
            testID={testID}
            style={{
                gap: spacing.xs,
                padding: spacing.sm,
                borderRadius: radii.button,
                backgroundColor: tokens.popSurfaceGlass,
            }}
        >
            {children}
        </View>
    );
}

function CountryBox({
    country,
    open,
    onPress,
    width,
}: {
    country: PhoneCountry;
    open: boolean;
    onPress: () => void;
    width: number;
}) {
    const { translate: t } = useI18n();
    return (
        <SelectBox
            testID="active-contact-country-select"
            label={`${t("activeContact.countryLabel")}: ${country.name}`}
            value={country.name}
            open={open}
            onPress={onPress}
            style={{ width }}
        />
    );
}

function CountryList({
    country,
    onSelect,
}: {
    country: PhoneCountry;
    onSelect: (country: PhoneCountry) => void;
}) {
    return (
        <OptionPanel testID="active-contact-country-list">
            {PHONE_COUNTRIES.map((candidate) => {
                const active = candidate.iso2 === country.iso2;
                return (
                    <ListRow
                        key={candidate.iso2}
                        testID={`active-contact-country-${candidate.iso2}`}
                        title={candidate.name}
                        selected={active}
                        trailing={
                            active ? (
                                <SelectionMark checked shape="round" size={20} />
                            ) : undefined
                        }
                        onPress={() => onSelect(candidate)}
                    />
                );
            })}
        </OptionPanel>
    );
}

export type PhoneFieldProps = {
    country: PhoneCountry;
    value: string;
    error?: string;
    countryOpen: boolean;
    onToggleCountry: () => void;
    onSelectCountry: (country: PhoneCountry) => void;
    onChangeText: (value: string) => void;
    onBlur: () => void;
    onSubmit: () => void;
};

export function PhoneField({
    country,
    value,
    error,
    countryOpen,
    onToggleCountry,
    onSelectCountry,
    onChangeText,
    onBlur,
    onSubmit,
}: PhoneFieldProps) {
    const { translate: t } = useI18n();
    const { width } = useWindowDimensions();
    const boxWidth = width <= 340 ? 96 : 112;
    return (
        <View style={{ gap: spacing.sm }}>
            <View style={{ flexDirection: "row", alignItems: "flex-start", gap: spacing.md }}>
                <CountryBox
                    country={country}
                    open={countryOpen}
                    onPress={onToggleCountry}
                    width={boxWidth}
                />
                <View style={{ flex: 1, minWidth: 0 }}>
                    <TextField
                        testID="active-contact-phone"
                        hideLabel
                        label={t("activeContact.fieldPhone")}
                        value={value}
                        onChangeText={onChangeText}
                        placeholder={t("activeContact.phonePlaceholder")}
                        keyboardType="phone-pad"
                        autoComplete="tel"
                        textContentType="telephoneNumber"
                        returnKeyType="done"
                        onSubmitEditing={onSubmit}
                        onBlur={onBlur}
                        error={error}
                        accessibilityLabel={t("activeContact.fieldPhone")}
                    />
                </View>
            </View>
            {countryOpen ? <CountryList country={country} onSelect={onSelectCountry} /> : null}
        </View>
    );
}

export type PhoneDisplayRowProps = {
    country: PhoneCountry;
    value: string;
};

export function PhoneDisplayRow({ country, value }: PhoneDisplayRowProps) {
    const { tokens, mode } = useTheme();
    const plane = usePlane();
    const { width } = useWindowDimensions();
    const boxWidth = width <= 340 ? 96 : 112;
    const background = controlBackground(plane, mode, "rest");
    return (
        <View
            testID="active-contact-phone-display"
            style={{ flexDirection: "row", gap: spacing.md }}
        >
            <View
                style={{
                    width: boxWidth,
                    minHeight: sizes.minTapTarget,
                    justifyContent: "center",
                    paddingHorizontal: spacing.lg,
                    borderRadius: radii.button,
                    backgroundColor: background,
                }}
            >
                <AppText variant="bodyMd" tone="primary" numberOfLines={1}>
                    {country.name}
                </AppText>
            </View>
            <View
                style={{
                    flex: 1,
                    minWidth: 0,
                    minHeight: sizes.minTapTarget,
                    justifyContent: "center",
                    paddingHorizontal: spacing.lg,
                    borderRadius: radii.button,
                    backgroundColor: background,
                }}
            >
                <AppText
                    testID="active-contact-phone-value"
                    variant="bodyMd"
                    tone="primary"
                    numberOfLines={1}
                >
                    {value}
                </AppText>
            </View>
        </View>
    );
}

export type LineFieldProps = {
    channels: readonly ActiveContactChannel[];
    selectedId: string | null;
    loading: boolean;
    open: boolean;
    onToggle: () => void;
    onSelect: (channel: ActiveContactChannel) => void;
};

export function LineField({
    channels,
    selectedId,
    loading,
    open,
    onToggle,
    onSelect,
}: LineFieldProps) {
    const { translate: t } = useI18n();
    const { tokens, mode } = useTheme();
    const plane = usePlane();
    if (channels.length === 0) {
        if (!loading) return null;
        return (
            <View
                testID="active-contact-line-loading"
                accessibilityState={{ busy: true }}
                style={{
                    minHeight: sizes.minTapTarget,
                    flexDirection: "row",
                    alignItems: "center",
                    paddingHorizontal: spacing.lg,
                    borderRadius: radii.button,
                    backgroundColor: controlBackground(plane, mode, "rest"),
                }}
            >
                <Skeleton width={160} height={12} />
            </View>
        );
    }
    const selected =
        channels.find((channel) => channel.integration_id === selectedId) ??
        channels.find((channel) => channel.selected) ??
        channels[0];
    return (
        <View style={{ gap: spacing.sm }}>
            <SelectBox
                testID="active-contact-line-select"
                label={t("activeContact.fieldLine")}
                value={selected?.label ?? t("activeContact.fieldLine")}
                open={open}
                onPress={onToggle}
            />
            {open ? (
                <OptionPanel testID="active-contact-line-list">
                    {channels.map((channel) => {
                        const active = channel.integration_id === selected?.integration_id;
                        return (
                            <ListRow
                                key={channel.integration_id}
                                testID={`active-contact-line-${channel.integration_id}`}
                                title={channel.label}
                                selected={active}
                                trailing={
                                    active ? (
                                        <SelectionMark checked shape="round" size={20} />
                                    ) : undefined
                                }
                                onPress={() => onSelect(channel)}
                            />
                        );
                    })}
                </OptionPanel>
            ) : null}
        </View>
    );
}

export type DepartmentFieldProps = {
    departments: readonly ActiveContactDepartment[];
    selectedId: string | null;
    open: boolean;
    onToggle: () => void;
    onSelect: (department: ActiveContactDepartment) => void;
};

export function DepartmentField({
    departments,
    selectedId,
    open,
    onToggle,
    onSelect,
}: DepartmentFieldProps) {
    const { translate: t } = useI18n();
    if (departments.length === 0) return null;
    const selected =
        departments.find((department) => department.id === selectedId) ?? departments[0];
    return (
        <View style={{ gap: spacing.sm }}>
            <SelectBox
                testID="active-contact-department-select"
                label={t("activeContact.fieldDestination")}
                value={selected?.name ?? ""}
                open={open}
                onPress={onToggle}
            />
            {open ? (
                <OptionPanel testID="active-contact-department-list">
                    {departments.map((department) => {
                        const active = department.id === selected?.id;
                        return (
                            <ListRow
                                key={department.id}
                                testID={`active-contact-department-${department.id}`}
                                title={department.name}
                                selected={active}
                                leading={
                                    <DepartmentSeal
                                        id={department.id}
                                        name={department.name}
                                        size={24}
                                        decorative
                                    />
                                }
                                trailing={
                                    active ? (
                                        <SelectionMark checked shape="round" size={20} />
                                    ) : undefined
                                }
                                onPress={() => onSelect(department)}
                            />
                        );
                    })}
                </OptionPanel>
            ) : null}
        </View>
    );
}

type ChoiceRowProps = {
    testID: string;
    title: string;
    hint: string;
    selected: boolean;
    onPress: () => void;
};

function ChoiceRow({ testID, title, hint, selected, onPress }: ChoiceRowProps) {
    const { tokens, mode, fontFamilies } = useTheme();
    const plane = usePlane();
    const { keyboardFocused, focusHandlers } = useFocusRing();
    return (
        <Pressable
            testID={testID}
            accessibilityRole="radio"
            accessibilityLabel={title}
            accessibilityHint={hint}
            accessibilityState={{ checked: selected }}
            onPress={onPress}
            onPressIn={focusHandlers.onPointerDown}
            onFocus={focusHandlers.onFocus}
            onBlur={focusHandlers.onBlur}
            style={({ pressed }) => [
                {
                    minHeight: sizes.minTapTarget,
                    flexDirection: "row",
                    alignItems: "center",
                    gap: spacing.md,
                    paddingVertical: spacing.sm,
                    paddingHorizontal: spacing.lg,
                    borderRadius: radii.button,
                    backgroundColor:
                        selected || pressed
                            ? controlBackground(plane, mode, "active")
                            : "transparent",
                },
                focusRing(keyboardFocused, tokens),
            ]}
        >
            <SelectionMark
                testID={`${testID}-mark`}
                checked={selected}
                shape="round"
                size={20}
            />
            <View style={{ flex: 1, minWidth: 0, gap: 2 }}>
                <AppText
                    variant="bodyMd"
                    style={{
                        color: selected ? tokens.popTextPrimary : tokens.popTextSecondary,
                        fontFamily: selected
                            ? fontFamilies.sansSemibold
                            : fontFamilies.sansRegular,
                    }}
                >
                    {title}
                </AppText>
                <AppText variant="bodySm" tone="muted">
                    {hint}
                </AppText>
            </View>
        </Pressable>
    );
}

export type DestinationChoicesProps = {
    destination: ActiveContactDestinationChoice;
    departments: readonly ActiveContactDepartment[];
    onPersonal: () => void;
    onDepartment: (department: ActiveContactDepartment) => void;
};

export function DestinationChoices({
    destination,
    departments,
    onPersonal,
    onDepartment,
}: DestinationChoicesProps) {
    const { translate: t } = useI18n();
    return (
        <View
            testID="active-contact-destination-group"
            accessibilityRole="radiogroup"
            accessibilityLabel={t("activeContact.fieldDestination")}
            style={{ gap: spacing.sm }}
        >
            <ChoiceRow
                testID="active-contact-destination-personal"
                title={t("activeContact.destinationPersonal")}
                hint={t("activeContact.destinationPersonalHint")}
                selected={destination.kind === "personal"}
                onPress={onPersonal}
            />
            {departments.length === 0 ? null : (
                <ChoiceRow
                    testID="active-contact-destination-department"
                    title={t("activeContact.destinationDepartment")}
                    hint={t("activeContact.destinationDepartmentHint")}
                    selected={destination.kind === "department"}
                    onPress={() => onDepartment(departments[0] as ActiveContactDepartment)}
                />
            )}
        </View>
    );
}

export type AssistantSwitchProps = {
    name: string;
    checked: boolean;
    onToggle: () => void;
};

export function AssistantSwitch({ name, checked, onToggle }: AssistantSwitchProps) {
    const { translate: t } = useI18n();
    const { tokens, fontFamilies } = useTheme();
    return (
        <Pressable
            testID="active-contact-assistant-switch"
            accessibilityRole="switch"
            accessibilityLabel={name}
            accessibilityHint={t("activeContact.infoAssistant")}
            accessibilityState={{ checked }}
            onPress={onToggle}
            style={{
                minHeight: sizes.minTapTarget,
                flexDirection: "row",
                alignItems: "center",
                gap: spacing.md,
                paddingVertical: spacing.sm,
            }}
        >
            <View style={{ flex: 1, minWidth: 0, gap: 2 }}>
                <AppText
                    variant="bodyMd"
                    tone="primary"
                    style={{ fontFamily: fontFamilies.sansSemibold }}
                >
                    {name}
                </AppText>
                <AppText
                    testID="active-contact-assistant-description"
                    variant="bodySm"
                    tone="muted"
                >
                    {t("activeContact.infoAssistant")}
                </AppText>
            </View>
            <View
                testID="active-contact-assistant-track"
                style={{
                    width: 40,
                    height: 24,
                    justifyContent: "center",
                    borderRadius: radii.full,
                    backgroundColor: checked
                        ? tokens.pophAccentInk
                        : tokens.popLineStrong,
                }}
            >
                <View
                    style={{
                        width: 18,
                        height: 18,
                        borderRadius: radii.full,
                        backgroundColor: checked
                            ? tokens.popSurfaceRaised
                            : tokens.popTextSecondary,
                        marginLeft: checked ? 19 : 3,
                    }}
                />
            </View>
        </Pressable>
    );
}

export type SelectedTargetRowProps = {
    name: string;
    subtitle?: string | null;
    ringColor?: string;
    onChange: () => void;
    testID?: string;
};

export function SelectedTargetRow({
    name,
    subtitle,
    ringColor,
    onChange,
    testID,
}: SelectedTargetRowProps) {
    const { translate: t } = useI18n();
    const { tokens, fontFamilies } = useTheme();
    return (
        <View
            testID={testID ?? "active-contact-selected-target"}
            style={{
                minHeight: 60,
                flexDirection: "row",
                alignItems: "center",
                gap: spacing.md,
                paddingHorizontal: spacing.md,
                paddingVertical: spacing.sm,
                borderRadius: radii.button,
                backgroundColor: tokens.popSurfaceGlass,
            }}
        >
            <Avatar name={name} size={32} ringColor={ringColor} />
            <View style={{ flex: 1, minWidth: 0, gap: 1 }}>
                <AppText
                    variant="bodyMd"
                    tone="primary"
                    numberOfLines={1}
                    style={{ fontFamily: fontFamilies.sansSemibold }}
                >
                    {name}
                </AppText>
                {subtitle === undefined || subtitle === null || subtitle === "" ? null : (
                    <AppText variant="bodySm" tone="muted" numberOfLines={1}>
                        {subtitle}
                    </AppText>
                )}
            </View>
            <Button
                testID="active-contact-change-target"
                variant="secondary"
                size="sm"
                onPress={onChange}
            >
                {t("activeContact.change")}
            </Button>
        </View>
    );
}

export function TargetPhoneBox({
    open,
    onPress,
}: {
    open: boolean;
    onPress: () => void;
}) {
    const { translate: t } = useI18n();
    const { tokens } = useTheme();
    return (
        <SelectBox
            testID="active-contact-target-select"
            label={`${t("activeContact.fieldTarget")}: ${t("activeContact.targetNewNumber")}`}
            value={t("activeContact.targetNewNumber")}
            open={open}
            onPress={onPress}
            leading={<IconPhone size={16} color={tokens.popTextSecondary} />}
        />
    );
}

export function ColleagueInfo({
    name,
    existingDirect,
}: {
    name: string;
    existingDirect: boolean;
}) {
    const { translate: t } = useI18n();
    const { tokens } = useTheme();
    return (
        <View
            testID="active-contact-colleague-info"
            style={{
                flexDirection: "row",
                alignItems: "flex-start",
                gap: spacing.md,
                padding: spacing.lg,
                borderRadius: radii.button,
                backgroundColor: tokens.popSurfaceGlass,
            }}
        >
            <View style={{ paddingTop: 2 }}>
                <IconMessage size={16} color={tokens.popInfoStrong} />
            </View>
            <View style={{ flex: 1, minWidth: 0, gap: spacing.xs }}>
                <AppText variant="bodyMd" tone="primary">
                    {t("activeContact.colleagueBody", { name })}
                </AppText>
                {existingDirect ? (
                    <AppText variant="bodySm" tone="secondary">
                        {t("activeContact.colleagueExisting")}
                    </AppText>
                ) : null}
            </View>
        </View>
    );
}
