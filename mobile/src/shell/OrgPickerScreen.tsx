import { useCallback, useMemo, useState } from "react";
import { View } from "react-native";
import { useRouter } from "expo-router";
import { useUiConfig } from "../core/uiConfig";
import { useI18n } from "../i18n";
import { IconChevronRight, IconLogOut } from "../icons";
import { useSession } from "../session";
import { spacing, useTheme } from "../theme";
import {
    AppText,
    Avatar,
    Button,
    EmptyState,
    ListRow,
    Screen,
    Surface,
    Tag,
} from "../ui";
import { orgOptions, orgSwitchErrorKey, type OrgOption } from "./OrgSwitcher";
import { orgPath } from "./routes";

export function OrgPickerScreen() {
    const { session, memberships, switchOrg, switching, signOut } = useSession();
    const config = useUiConfig();
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const router = useRouter();
    const [pendingId, setPendingId] = useState<string | null>(null);
    const [error, setError] = useState<string | null>(null);
    const [signingOut, setSigningOut] = useState(false);
    const options = useMemo(
        () => orgOptions(session === null ? null : { orgs: session.orgs, memberships }),
        [session, memberships],
    );
    const busy = pendingId !== null || switching;

    const choose = useCallback(
        async (option: OrgOption) => {
            if (busy) return;
            if (option.current) {
                if (option.orgId !== null) {
                    setError(null);
                    router.replace(orgPath(option.orgId, "inbox"));
                }
                return;
            }
            setPendingId(option.tenantId);
            setError(null);
            try {
                const org = await switchOrg(option.tenantId);
                setPendingId(null);
                router.replace(orgPath(org.id, "inbox"));
            } catch (failure) {
                setError(translate(orgSwitchErrorKey(failure)));
                setPendingId(null);
            }
        },
        [busy, router, switchOrg, translate],
    );

    const handleSignOut = useCallback(async () => {
        if (signingOut) return;
        setSigningOut(true);
        setError(null);
        try {
            await signOut();
            router.replace("/login");
        } catch {
            setError(translate("shell.accountSignOutFailed"));
        } finally {
            setSigningOut(false);
        }
    }, [signingOut, signOut, router, translate]);

    return (
        <Screen
            title={translate("shell.orgPickerTitle")}
            eyebrow={config.product_name}
            description={translate("shell.orgPickerDescription")}
            testID="org-picker-screen"
        >
            {options.length === 0 ? (
                <EmptyState testID="org-picker-empty" title={translate("navigation.orgNone")} />
            ) : (
                <Surface tone="card" rounded="card" padding="none">
                    <View>
                        {options.map((option, index) => {
                            const pending = pendingId === option.tenantId;
                            return (
                                <ListRow
                                    key={option.key}
                                    testID={`org-option-${option.tenantId}`}
                                    title={option.name}
                                    description={
                                        pending
                                            ? translate("navigation.orgSwitchInProgress")
                                            : undefined
                                    }
                                    leading={<Avatar name={option.name} size={36} />}
                                    trailing={
                                        option.current ? (
                                            <Tag tone="accent">
                                                {translate("navigation.organizationCurrent")}
                                            </Tag>
                                        ) : (
                                            <IconChevronRight
                                                size={16}
                                                color={tokens.popTextMuted}
                                            />
                                        )
                                    }
                                    selected={option.current}
                                    disabled={busy}
                                    showDivider={index < options.length - 1}
                                    onPress={() => {
                                        void choose(option);
                                    }}
                                />
                            );
                        })}
                    </View>
                </Surface>
            )}
            {error === null ? null : (
                <AppText tone="danger" testID="org-picker-error">
                    {error}
                </AppText>
            )}
            <Button
                testID="org-picker-sign-out"
                variant="ghost"
                fullWidth
                loading={signingOut}
                icon={<IconLogOut size={16} />}
                onPress={() => {
                    void handleSignOut();
                }}
            >
                {translate("shell.accountSignOut")}
            </Button>
        </Screen>
    );
}
