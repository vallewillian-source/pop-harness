import { useContext, type ReactNode } from "react";
import { Pressable, useWindowDimensions, View } from "react-native";
import { SafeAreaInsetsContext, type EdgeInsets } from "react-native-safe-area-context";
import { useI18n } from "../i18n";
import { IconAddressBook, IconMessage, IconUser, IconUsers, MascotIcon } from "../icons";
import { radii, spacing, useTheme } from "../theme";
import { AppText, Badge } from "../ui";
import type { ShellTabId } from "./routes";

const ZERO_INSETS: EdgeInsets = { top: 0, right: 0, bottom: 0, left: 0 };
export const TAB_BAR_LABEL_FONT_SIZE = 11;
export const TAB_BAR_LABEL_CHAR_WIDTH = 6;
export const TAB_BAR_TAB_HORIZONTAL_PADDING = spacing.micro * 2;
export const TAB_BAR_FIVE_TABS = 5;

export function estimatedTabLabelWidth(label: string, fontScale: number): number {
    const scale = Number.isFinite(fontScale) && fontScale > 0 ? fontScale : 1;
    return label.length * TAB_BAR_LABEL_CHAR_WIDTH * scale;
}

export function shouldKeepAccountTab(
    contactsAvailable: boolean,
    availableWidth: number,
    fontScale: number,
    labels: readonly string[],
): boolean {
    if (!contactsAvailable) return true;
    if (!Number.isFinite(availableWidth) || availableWidth <= 0) return true;
    const perTab = availableWidth / TAB_BAR_FIVE_TABS - TAB_BAR_TAB_HORIZONTAL_PADDING;
    const widest = labels.reduce(
        (width, label) => Math.max(width, estimatedTabLabelWidth(label, fontScale)),
        0,
    );
    return perTab >= widest;
}

export type ShellTabBarProps = {
    active: ShellTabId;
    contactsAvailable?: boolean;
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
    contactsAvailable = false,
    inboxUnread = 0,
    internalUnread = 0,
    onSelect,
    testID,
}: ShellTabBarProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const insets = useContext(SafeAreaInsetsContext) ?? ZERO_INSETS;
    const dimensions = useWindowDimensions();
    const fontScale = dimensions.fontScale ?? 1;
    const labels = {
        inbox: translate("shell.navInbox"),
        internal: translate("inbox.scopeInternal"),
        contacts: translate("contacts.title"),
        bot: translate("assistant.headerTitle"),
        account: translate("shell.accountName"),
    };
    const availableWidth = dimensions.width - insets.left - insets.right;
    const showAccount = shouldKeepAccountTab(contactsAvailable, availableWidth, fontScale, [
        labels.inbox,
        labels.internal,
        labels.contacts,
        labels.bot,
        labels.account,
    ]);
    const tabs: TabSpec[] = [
        {
            id: "inbox",
            label: labels.inbox,
            icon: <IconMessage size={20} color={active === "inbox" ? tokens.pophAccentInk : tokens.popTextMuted} />,
            badge: inboxUnread,
        },
        {
            id: "internal",
            label: labels.internal,
            icon: <IconUsers size={20} color={active === "internal" ? tokens.pophAccentInk : tokens.popTextMuted} />,
            badge: internalUnread,
        },
    ];
    if (contactsAvailable) {
        tabs.push({
            id: "contacts",
            label: labels.contacts,
            icon: (
                <IconAddressBook
                    size={20}
                    color={active === "contacts" ? tokens.pophAccentInk : tokens.popTextMuted}
                />
            ),
            badge: 0,
        });
    }
    tabs.push({
        id: "bot",
        label: labels.bot,
        icon: (
            <MascotIcon
                size={22}
                color={active === "bot" ? tokens.pophAccentInk : tokens.popTextMuted}
                faceColor={tokens.popSurfacePanel}
            />
        ),
        badge: 0,
    });
    if (showAccount) {
        tabs.push({
            id: "account",
            label: labels.account,
            icon: <IconUser size={20} color={active === "account" ? tokens.pophAccentInk : tokens.popTextMuted} />,
            badge: 0,
        });
    }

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
                                fontSize: TAB_BAR_LABEL_FONT_SIZE,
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
