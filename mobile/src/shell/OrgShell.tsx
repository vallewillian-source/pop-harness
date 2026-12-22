import { useContext, useState, type ReactNode } from "react";
import { KeyboardAvoidingView, Pressable, useWindowDimensions, View } from "react-native";
import { usePathname, useRouter } from "expo-router";
import { SafeAreaInsetsContext, type EdgeInsets } from "react-native-safe-area-context";
import { useI18n } from "../i18n";
import { BrandSymbol } from "../brand/BrandMark";
import { IconBuilding, IconChevronDown } from "../icons";
import { embeddedBrand } from "../platform/brand";
import { useSession } from "../session";
import { radii, spacing, useTheme } from "../theme";
import { AppText, Avatar, Badge, IconButton } from "../ui";
import { isCompactKeyboardLayout, useKeyboardHeight } from "../ui/useKeyboardOpen";
import { useOrgEventsContext } from "./OrgEventsProvider";
import { OrgSwitcher } from "./OrgSwitcher";
import { activeTabFromPath, orgPath, type ShellTabId } from "./routes";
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
            {compactKeyboard ? null : (
            <View
                testID="org-header"
                style={{
                    flexDirection: "row",
                    alignItems: "center",
                    gap: spacing.md,
                    minHeight: 56,
                    paddingLeft: spacing.lg + insets.left,
                    paddingRight: spacing.lg + insets.right,
                    paddingTop: spacing.md + insets.top,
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
                        tone={live ? "success" : "neutral"}
                        accessibilityLabel={translate(
                            live ? "inbox.live" : "inbox.liveReconnecting",
                        )}
                    />
                    <AppText
                        testID="org-events-status-label"
                        variant="bodySm"
                        tone="muted"
                        numberOfLines={1}
                    >
                        {translate(live ? "inbox.live" : "inbox.liveReconnecting")}
                    </AppText>
                </View>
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
            <View
                testID="org-content"
                style={{
                    flex: 1,
                    paddingTop: compactKeyboard ? Math.max(0, insets.top - spacing.md) : 0,
                    paddingLeft: insets.left,
                    paddingRight: insets.right,
                }}
            >
                <SafeAreaInsetsContext.Provider value={ZERO_INSETS}>
                    {children}
                </SafeAreaInsetsContext.Provider>
            </View>
            {keyboardOpen ? null : (
                <ShellTabBar
                    active={active}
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
