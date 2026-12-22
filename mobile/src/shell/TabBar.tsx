import { useContext, type ReactNode } from "react";
import { Pressable, View } from "react-native";
import { SafeAreaInsetsContext, type EdgeInsets } from "react-native-safe-area-context";
import { useI18n } from "../i18n";
import { IconBot, IconMessage, IconUser, IconUsers } from "../icons";
import { radii, spacing, useTheme } from "../theme";
import { AppText, Badge } from "../ui";
import type { ShellTabId } from "./routes";

const ZERO_INSETS: EdgeInsets = { top: 0, right: 0, bottom: 0, left: 0 };

export type ShellTabBarProps = {
    active: ShellTabId;
    inboxUnread?: number;
    internalUnread?: number;
    onSelect: (tab: ShellTabId) => void;
    testID?: string;
};

type TabSpec = {
    id: ShellTabId;
    label: string;
    icon: ReactNode;
    badge: number;
};

export function ShellTabBar({
    active,
    inboxUnread = 0,
    internalUnread = 0,
    onSelect,
    testID,
}: ShellTabBarProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const insets = useContext(SafeAreaInsetsContext) ?? ZERO_INSETS;
    const tabs: TabSpec[] = [
        {
            id: "inbox",
            label: translate("shell.navInbox"),
            icon: <IconMessage size={20} color={active === "inbox" ? tokens.pophAccentInk : tokens.popTextMuted} />,
            badge: inboxUnread,
        },
        {
            id: "internal",
            label: translate("inbox.scopeInternal"),
            icon: <IconUsers size={20} color={active === "internal" ? tokens.pophAccentInk : tokens.popTextMuted} />,
            badge: internalUnread,
        },
        {
            id: "bot",
            label: translate("assistant.headerTitle"),
            icon: <IconBot size={20} color={active === "bot" ? tokens.pophAccentInk : tokens.popTextMuted} />,
            badge: 0,
        },
        {
            id: "account",
            label: translate("shell.accountName"),
            icon: <IconUser size={20} color={active === "account" ? tokens.pophAccentInk : tokens.popTextMuted} />,
            badge: 0,
        },
    ];

    return (
        <View
            testID={testID ?? "shell-tabbar"}
            accessibilityRole="tablist"
            accessibilityLabel={translate("shell.tabBarLabel")}
            style={{
                flexDirection: "row",
                alignItems: "stretch",
                backgroundColor: tokens.popSurfacePanel,
                borderTopWidth: 1,
                borderTopColor: tokens.popLine,
                paddingLeft: insets.left,
                paddingRight: insets.right,
                paddingBottom: insets.bottom,
            }}
        >
            {tabs.map((tab) => {
                const selected = active === tab.id;
                const color = selected ? tokens.pophAccentInk : tokens.popTextMuted;
                return (
                    <Pressable
                        key={tab.id}
                        testID={`tab-${tab.id}`}
                        accessibilityRole="tab"
                        accessibilityLabel={tab.label}
                        accessibilityState={{ selected }}
                        aria-selected={selected}
                        onPress={() => onSelect(tab.id)}
                        style={{
                            flex: 1,
                            minWidth: 44,
                            minHeight: 56,
                            alignItems: "center",
                            justifyContent: "center",
                            gap: 2,
                            paddingVertical: spacing.sm,
                            paddingHorizontal: spacing.micro,
                            borderRadius: radii.item,
                        }}
                    >
                        <View
                            style={{
                                width: 40,
                                height: 28,
                                alignItems: "center",
                                justifyContent: "center",
                            }}
                        >
                            {tab.icon}
                            {tab.badge > 0 ? (
                                <View style={{ position: "absolute", top: -6, right: -12 }}>
                                    <Badge
                                        testID={`tab-${tab.id}-badge`}
                                        count={tab.badge}
                                        tone="accent"
                                        accessibilityLabel={translate("navigation.unreadCount", {
                                            count: tab.badge,
                                        })}
                                    />
                                </View>
                            ) : null}
                        </View>
                        <AppText
                            variant="labelMd"
                            numberOfLines={1}
                            style={{
                                color,
                                fontSize: 11,
                                lineHeight: 14,
                            }}
                        >
                            {tab.label}
                        </AppText>
                    </Pressable>
                );
            })}
        </View>
    );
}
