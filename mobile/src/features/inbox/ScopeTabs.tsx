import { Pressable, ScrollView, View } from "react-native";
import { radii, sizes, spacing, useTheme } from "../../theme";
import { AppText } from "../../ui";
import type { InboxScope } from "./inboxData";

export type ScopeTab = {
    id: InboxScope;
    label: string;
    count: number;
    attention?: boolean;
};

export type ScopeTabsProps = {
    tabs: readonly ScopeTab[];
    value: InboxScope;
    onChange: (id: InboxScope) => void;
    label: string;
    testID?: string;
};

export function ScopeTabs({ tabs, value, onChange, label, testID }: ScopeTabsProps) {
    const { tokens } = useTheme();
    return (
        <ScrollView
            testID={testID}
            horizontal
            showsHorizontalScrollIndicator={false}
            accessibilityRole="tablist"
            accessibilityLabel={label}
            contentContainerStyle={{
                flexDirection: "row",
                alignItems: "stretch",
                gap: spacing.xs,
            }}
            style={{ minHeight: sizes.minTapTarget, flexGrow: 0 }}
        >
            {tabs.map((tab) => {
                const selected = tab.id === value;
                const highlighted = tab.attention === true && tab.count > 0;
                return (
                    <Pressable
                        key={tab.id}
                        testID={`scope-tab-${tab.id}`}
                        accessibilityRole="tab"
                        accessibilityLabel={tab.label}
                        accessibilityState={{ selected }}
                        aria-selected={selected}
                        onPress={() => {
                            if (selected) return;
                            onChange(tab.id);
                        }}
                        style={{
                            minHeight: sizes.minTapTarget,
                            minWidth: sizes.minTapTarget,
                            justifyContent: "center",
                            paddingHorizontal: spacing.lg,
                            borderBottomWidth: 2,
                            borderBottomColor: selected
                                ? tokens.pophAccentInk
                                : "transparent",
                        }}
                    >
                        <View
                            style={{
                                flexDirection: "row",
                                alignItems: "center",
                                justifyContent: "center",
                                gap: spacing.xs,
                            }}
                        >
                            <AppText
                                variant="labelMd"
                                numberOfLines={1}
                                style={{
                                    color: selected
                                        ? tokens.popTextPrimary
                                        : tokens.popTextMuted,
                                }}
                            >
                                {tab.label}
                            </AppText>
                            <AppText
                                testID={`scope-tab-${tab.id}-count`}
                                variant="monoBody"
                                numberOfLines={1}
                                style={{
                                    fontSize: 10,
                                    lineHeight: 14,
                                    fontWeight: highlighted ? "700" : "400",
                                    paddingHorizontal: highlighted ? spacing.sm : 0,
                                    borderRadius: radii.chip,
                                    backgroundColor: highlighted
                                        ? tokens.popAccentSoft
                                        : "transparent",
                                    color: highlighted
                                        ? tokens.pophAccentInk
                                        : tokens.popTextMuted,
                                }}
                            >
                                {tab.count}
                            </AppText>
                        </View>
                    </Pressable>
                );
            })}
        </ScrollView>
    );
}
