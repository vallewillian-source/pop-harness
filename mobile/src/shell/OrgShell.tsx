import { useState, type ReactNode } from "react";
import { Pressable, View } from "react-native";
import { usePathname, useRouter } from "expo-router";
import { useI18n } from "../i18n";
import { IconBuilding, IconChevronDown } from "../icons";
import { useSession } from "../session";
import { radii, spacing, useTheme } from "../theme";
import { AppText, Avatar, Badge, IconButton } from "../ui";
import { useOrgEventsContext } from "./OrgEventsProvider";
import { OrgSwitcher } from "./OrgSwitcher";
import { activeTabFromPath, orgPath, type ShellTabId } from "./routes";
import { ShellTabBar } from "./TabBar";

export type OrgShellProps = {
    orgId: string;
    children?: ReactNode;
};

export function OrgShell({ orgId, children }: OrgShellProps) {
    const { session } = useSession();
    const { translate } = useI18n();
    const { tokens } = useTheme();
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
    const active = activeTabFromPath(pathname);
    const live = status === "open";

    const openTab = (tab: ShellTabId) => {
        if (tab === active) return;
        router.replace(orgPath(orgId, tab));
    };

    return (
        <View style={{ flex: 1, backgroundColor: tokens.popBg }}>
            <View
                testID="org-header"
                style={{
                    flexDirection: "row",
                    alignItems: "center",
                    gap: spacing.md,
                    minHeight: 56,
                    paddingHorizontal: spacing.lg,
                    paddingVertical: spacing.md,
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
                    <IconBuilding size={18} color={tokens.popTextSecondary} />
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
            <View style={{ flex: 1 }}>{children}</View>
            <ShellTabBar
                active={active}
                inboxUnread={inboxUnread}
                internalUnread={internalUnread}
                onSelect={openTab}
            />
            <OrgSwitcher
                visible={switcherOpen}
                onClose={() => setSwitcherOpen(false)}
                currentOrgId={orgId}
            />
        </View>
    );
}
