import { useContext, useState, type ReactNode } from "react";
import { KeyboardAvoidingView, Pressable, useWindowDimensions, View } from "react-native";
import { usePathname, useRouter } from "expo-router";
import { SafeAreaInsetsContext, type EdgeInsets } from "react-native-safe-area-context";
import { useI18n } from "../i18n";
import { BrandSymbol } from "../brand/BrandMark";
import { IconBuilding, IconChevronDown } from "../icons";
import { useContactsCapability } from "../features/contacts/contactsCapability";
import { embeddedBrand } from "../platform/brand";
import { useSession } from "../session";
import { radii, spacing, useTheme } from "../theme";
import { AppText, Avatar, Badge, IconButton } from "../ui";
import { isCompactKeyboardLayout, useKeyboardHeight } from "../ui/useKeyboardOpen";
import { ConnectionBar } from "./ConnectionBar";
import { useOrgEventsContext } from "./OrgEventsProvider";
import { OrgSwitcher } from "./OrgSwitcher";
import {
    activeTabFromPath,
    isContactDetailPath,
    isConversationPath,
    orgPath,
    type ShellTabId,
} from "./routes";
import { ShellTabBar } from "./TabBar";

const ZERO_INSETS: EdgeInsets = { top: 0, right: 0, bottom: 0, left: 0 };

export type OrgShellProps = {
    orgId: string;
    children?: ReactNode;
};

export function OrgShell({ orgId, children }: OrgShellProps) {
    const { session } = useSession();
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const insets = useContext(SafeAreaInsetsContext) ?? ZERO_INSETS;
    const keyboardHeight = useKeyboardHeight();
    const windowHeight = useWindowDimensions().height;
    const keyboardOpen = keyboardHeight > 0;
    const compactKeyboard = isCompactKeyboardLayout(windowHeight, keyboardHeight);
    const router = useRouter();
    const pathname = usePathname();
    const { inboxUnread, internalUnread, status } = useOrgEventsContext();
    const [switcherOpen, setSwitcherOpen] = useState(false);
    const org = session?.orgs.find(
        (candidate) => candidate.id === orgId || candidate.external_tenant_id === orgId,
    );
    const orgName = org?.name ?? "";
    const accountName =
        session?.user?.display_name?.trim() || session?.user?.email?.trim() || "?";
    const brand = embeddedBrand();
    const active = activeTabFromPath(pathname);
    const live = status === "open";
    const conversationRoute = isConversationPath(pathname);
    const contactDetailRoute = isContactDetailPath(pathname);
    const fullScreenRoute = conversationRoute || contactDetailRoute;
    const contactsAvailable = useContactsCapability(orgId);
    const childInsets: EdgeInsets = fullScreenRoute
        ? { top: 0, left: 0, right: 0, bottom: insets.bottom }
        : ZERO_INSETS;

    const openTab = (tab: ShellTabId) => {
        if (tab === active) return;
        router.replace(orgPath(orgId, tab));
    };

    return (
        <KeyboardAvoidingView
            testID="org-shell-kav"
            behavior="padding"
            style={{ flex: 1, backgroundColor: tokens.popBg }}
        >
            <View
                testID="org-shell-top"
                style={{
                    paddingTop: insets.top,
                    paddingLeft: insets.left,
                    paddingRight: insets.right,
                    backgroundColor: tokens.popSurfacePanel,
                }}
            >
                <ConnectionBar />
                {fullScreenRoute || compactKeyboard ? null : (
                    <View
                        testID="org-header"
                        style={{
                            flexDirection: "row",
                            alignItems: "center",
                            gap: spacing.md,
                            minHeight: 56,
                            paddingLeft: spacing.lg,
                            paddingRight: spacing.lg,
                            paddingTop: spacing.md,
                            paddingBottom: spacing.md,
                            backgroundColor: tokens.popSurfacePanel,
                            borderBottomWidth: 1,
                            borderBottomColor: tokens.popLine,
                        }}
                    >
                        <Pressable
                            testID="org-switcher-button"
                            accessibilityRole="button"
                            accessibilityLabel={translate("navigation.organizationSwitcher", {
                                name: orgName,
                            })}
                            onPress={() => setSwitcherOpen(true)}
                            style={{
                                flex: 1,
                                minWidth: 0,
                                minHeight: 44,
                                flexDirection: "row",
                                alignItems: "center",
                                gap: spacing.md,
                                paddingHorizontal: spacing.md,
                                borderRadius: radii.item,
                            }}
                        >
                            {brand?.symbol ? (
                                <BrandSymbol brand={brand} testID="org-brand-symbol" />
                            ) : (
                                <IconBuilding size={18} color={tokens.popTextSecondary} />
                            )}
                            <View style={{ flex: 1, minWidth: 0 }}>
                                <AppText variant="labelCaps" tone="muted" numberOfLines={1}>
                                    {translate("shell.orgLabel")}
                                </AppText>
                                <AppText
                                    testID="org-header-name"
                                    variant="labelMd"
                                    tone="primary"
                                    numberOfLines={1}
                                >
                                    {orgName}
                                </AppText>
                            </View>
                            <IconChevronDown size={14} color={tokens.popTextMuted} />
                        </Pressable>
                        {live ? (
                            <View
                                testID="org-events-status"
                                style={{
                                    flexDirection: "row",
                                    alignItems: "center",
                                    gap: spacing.sm,
                                }}
                            >
                                <Badge
                                    dot
                                    tone="success"
                                    accessibilityLabel={translate("inbox.live")}
                                />
                                <AppText
                                    testID="org-events-status-label"
                                    variant="bodySm"
                                    tone="muted"
                                    numberOfLines={1}
                                >
                                    {translate("inbox.live")}
                                </AppText>
                            </View>
                        ) : null}
                        <IconButton
                            testID="header-account-button"
                            label={translate("shell.accountMenuLabel")}
                            variant="ghost"
                            onPress={() => openTab("account")}
                        >
                            <Avatar name={accountName} size={32} />
                        </IconButton>
                    </View>
                )}
            </View>
            <View
                testID="org-content"
                style={{
                    flex: 1,
                    paddingLeft: insets.left,
                    paddingRight: insets.right,
                }}
            >
                <SafeAreaInsetsContext.Provider value={childInsets}>
                    {children}
                </SafeAreaInsetsContext.Provider>
            </View>
            {keyboardOpen || fullScreenRoute ? null : (
                <ShellTabBar
                    active={active}
                    contactsAvailable={contactsAvailable}
                    inboxUnread={inboxUnread}
                    internalUnread={internalUnread}
                    onSelect={openTab}
                />
            )}
            <OrgSwitcher
                visible={switcherOpen}
                onClose={() => setSwitcherOpen(false)}
                currentOrgId={orgId}
            />
        </KeyboardAvoidingView>
    );
}
