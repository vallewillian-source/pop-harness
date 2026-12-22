import { Pressable, View, type StyleProp, type ViewStyle } from "react-native";
import { sizes, spacing, useTheme } from "../theme";
import { AppText } from "./AppText";
import { focusRing, useFocusRing } from "./focus";

export type UnderlineTab = {
    id: string;
    label: string;
    disabled?: boolean;
};

export type UnderlineTabsProps = {
    tabs: ReadonlyArray<UnderlineTab>;
    value: string;
    onChange: (id: string) => void;
    label: string;
    testID?: string;
    style?: StyleProp<ViewStyle>;
};

function UnderlineTabButton({
    tab,
    active,
    onSelect,
}: {
    tab: UnderlineTab;
    active: boolean;
    onSelect: (id: string) => void;
}) {
    const { tokens } = useTheme();
    const { keyboardFocused, focusHandlers } = useFocusRing();
    const disabled = tab.disabled === true;
    return (
        <Pressable
            testID={`tab-${tab.id}`}
            accessibilityRole="tab"
            accessibilityLabel={tab.label}
            accessibilityState={{ selected: active, disabled }}
            disabled={disabled}
            onPress={() => {
                if (disabled || active) return;
                onSelect(tab.id);
            }}
            onFocus={focusHandlers.onFocus}
            onBlur={focusHandlers.onBlur}
            onPressIn={focusHandlers.onPointerDown}
            style={[
                {
                    minHeight: sizes.minTapTarget,
                    justifyContent: "center",
                    borderRadius: 2,
                    opacity: disabled ? 0.4 : 1,
                },
                focusRing(keyboardFocused, tokens),
            ]}
        >
            <View
                style={{
                    minHeight: sizes.minTapTarget - 4,
                    justifyContent: "center",
                    paddingHorizontal: 14,
                    borderBottomWidth: 2,
                    borderBottomColor: active ? tokens.pophAccentInk : "transparent",
                }}
            >
                <AppText
                    variant="labelMd"
                    style={{
                        color: active ? tokens.popTextPrimary : tokens.popTextMuted,
                    }}
                >
                    {tab.label}
                </AppText>
            </View>
        </Pressable>
    );
}

export function UnderlineTabs({
    tabs,
    value,
    onChange,
    label,
    testID,
    style,
}: UnderlineTabsProps) {
    return (
        <View
            testID={testID}
            accessibilityRole="tablist"
            accessibilityLabel={label}
            style={[
                {
                    flexDirection: "row",
                    flexWrap: "wrap",
                    alignItems: "stretch",
                    gap: spacing.micro,
                    minHeight: sizes.minTapTarget,
                    backgroundColor: "transparent",
                },
                style,
            ]}
        >
            {tabs.map((tab) => (
                <UnderlineTabButton
                    key={tab.id}
                    tab={tab}
                    active={tab.id === value}
                    onSelect={onChange}
                />
            ))}
        </View>
    );
}
