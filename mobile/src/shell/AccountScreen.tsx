import { useCallback, useState } from "react";
import { View } from "react-native";
import { useRouter } from "expo-router";
import { useI18n, type Locale } from "../i18n";
import { IconBuilding, IconChevronRight, IconLogOut } from "../icons";
import { useSession } from "../session";
import { spacing, useTheme, type ThemeMode } from "../theme";
import {
    AppText,
    Avatar,
    Button,
    ListRow,
    Screen,
    Surface,
    Tag,
    UnderlineTabs,
} from "../ui";
import { OrgSwitcher } from "./OrgSwitcher";

const ROLE_KEYS: Record<string, string> = {
    owner: "shell.roleOwner",
    admin: "shell.roleAdmin",
    manager: "shell.roleManager",
    operator: "shell.roleOperator",
    viewer: "shell.roleViewer",
    service: "shell.roleService",
};

export type AccountScreenProps = {
    orgId: string;
};

export function AccountScreen({ orgId }: AccountScreenProps) {
    const { session, signOut, activeOrgId } = useSession();
    const { translate, locale, setLocale } = useI18n();
    const { mode, setTheme, tokens } = useTheme();
    const router = useRouter();
    const [switcherOpen, setSwitcherOpen] = useState(false);
    const [signingOut, setSigningOut] = useState(false);
    const [signOutError, setSignOutError] = useState<string | null>(null);
    const user = session?.user;
    const displayName = user?.display_name?.trim() || user?.email || "?";
    const email = user?.email ?? "";
    const targetOrgId = orgId === "" ? (activeOrgId ?? "") : orgId;
    const org = session?.orgs.find((candidate) => candidate.id === targetOrgId);
    const orgName = org?.name ?? "";
    const roleKey =
        session?.role === null || session?.role === undefined
            ? null
            : (ROLE_KEYS[session.role] ?? null);

    const handleSignOut = useCallback(async () => {
        if (signingOut) return;
        setSigningOut(true);
        setSignOutError(null);
        try {
            await signOut();
            router.replace("/login");
        } catch {
            setSignOutError(translate("shell.accountSignOutFailed"));
        } finally {
            setSigningOut(false);
        }
    }, [signingOut, signOut, router, translate]);

    return (
        <Screen title={translate("shell.accountName")} testID="account-screen">
            <Surface tone="card" rounded="card" padding="xl" style={{ gap: spacing.lg }}>
                <View style={{ flexDirection: "row", alignItems: "center", gap: spacing.lg }}>
                    <Avatar name={displayName} size={56} />
                    <View style={{ flex: 1, minWidth: 0, gap: spacing.xs }}>
                        <AppText
                            testID="account-name"
                            variant="titleMd"
                            tone="primary"
                            numberOfLines={1}
                        >
                            {displayName}
                        </AppText>
                        <AppText
                            testID="account-email"
                            variant="bodySm"
                            tone="secondary"
                            numberOfLines={1}
                        >
                            {email}
                        </AppText>
                        {roleKey === null ? null : (
                            <View style={{ flexDirection: "row", marginTop: spacing.xs }}>
                                <Tag tone="neutral">{translate(roleKey)}</Tag>
                            </View>
                        )}
                    </View>
                </View>
            </Surface>
            <View style={{ gap: spacing.md }}>
                <AppText variant="labelCaps" tone="muted">
                    {translate("shell.accountOrganizationSection")}
                </AppText>
                <Surface tone="card" rounded="card" padding="none">
                    <ListRow
                        testID="account-org-row"
                        title={orgName}
                        description={translate("shell.accountSwitchOrganization")}
                        leading={<IconBuilding size={18} color={tokens.popTextSecondary} />}
                        trailing={<IconChevronRight size={16} color={tokens.popTextMuted} />}
                        onPress={() => setSwitcherOpen(true)}
                    />
                </Surface>
            </View>
            <View style={{ gap: spacing.md }}>
                <AppText variant="labelCaps" tone="muted">
                    {translate("shell.accountPreferencesTitle")}
                </AppText>
                <Surface tone="card" rounded="card" padding="lg" style={{ gap: spacing.md }}>
                    <AppText variant="labelMd" tone="secondary">
                        {translate("shell.accountThemeLabel")}
                    </AppText>
                    <UnderlineTabs
                        testID="account-theme"
                        label={translate("shell.accountThemeLabel")}
                        value={mode}
                        onChange={(id) => setTheme(id as ThemeMode)}
                        tabs={[
                            { id: "dark", label: translate("shell.themeDark") },
                            { id: "light", label: translate("shell.themeLight") },
                        ]}
                    />
                    <AppText variant="labelMd" tone="secondary">
                        {translate("common.languageSwitcherLabel")}
                    </AppText>
                    <UnderlineTabs
                        testID="account-language"
                        label={translate("common.languageSwitcherLabel")}
                        value={locale}
                        onChange={(id) => setLocale(id as Locale)}
                        tabs={[
                            { id: "pt-BR", label: translate("common.languagePortuguese") },
                            { id: "en-US", label: translate("common.languageEnglish") },
                        ]}
                    />
                </Surface>
            </View>
            <View style={{ gap: spacing.md }}>
                {signOutError === null ? null : (
                    <AppText tone="danger" testID="account-sign-out-error">
                        {signOutError}
                    </AppText>
                )}
                <Button
                    testID="account-sign-out"
                    variant="danger"
                    fullWidth
                    loading={signingOut}
                    icon={<IconLogOut size={16} />}
                    onPress={() => {
                        void handleSignOut();
                    }}
                >
                    {translate("shell.accountSignOut")}
                </Button>
            </View>
            <OrgSwitcher
                visible={switcherOpen}
                onClose={() => setSwitcherOpen(false)}
                currentOrgId={targetOrgId}
            />
        </Screen>
    );
}
