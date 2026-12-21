import { useCallback, useMemo, useState } from "react";
import { View } from "react-native";
import { useRouter } from "expo-router";
import type { Org } from "@console/api/client";
import { OrgSwitchError } from "@console/session/organization";
import { useI18n } from "../i18n";
import { IconChevronRight } from "../icons";
import { useSession } from "../session";
import type { Membership } from "../session";
import { spacing, useTheme } from "../theme";
import { AppText, Avatar, EmptyState, ListRow, Sheet, Tag } from "../ui";
import { orgPath } from "./routes";

export type OrgOption = {
    key: string;
    orgId: string | null;
    tenantId: string;
    name: string;
    current: boolean;
};

export type OrgOptionSource = {
    orgs: readonly Org[];
    memberships: readonly Membership[];
};

export function orgOptions(
    source: OrgOptionSource | null,
    currentOrgId: string | null = null,
): OrgOption[] {
    if (source === null) return [];
    return source.memberships.map((membership) => {
        const org = source.orgs.find(
            (candidate) =>
                candidate.id === membership.tenantId ||
                candidate.external_tenant_id === membership.tenantId,
        );
        const orgId = org?.id ?? null;
        const name = (org?.name ?? membership.name).trim();
        return {
            key: membership.tenantId,
            orgId,
            tenantId: membership.tenantId,
            name: name === "" ? membership.tenantId : name,
            current:
                membership.current || (currentOrgId !== null && orgId === currentOrgId),
        };
    });
}

export function orgSwitchErrorKey(error: unknown): string {
    if (error instanceof OrgSwitchError) {
        if (error.kind === "already-switching") return "navigation.orgSwitchInProgress";
        if (error.kind === "not-a-member") return "navigation.orgSwitchNotMember";
        if (error.kind === "org-not-mapped") return "navigation.orgSwitchNotMapped";
    }
    return "navigation.orgSwitchFailed";
}

export type OrgSwitcherSheetProps = {
    visible: boolean;
    onClose: () => void;
    options: readonly OrgOption[];
    pendingId: string | null;
    busy: boolean;
    error: string | null;
    onSelect: (option: OrgOption) => void;
};

export function OrgSwitcherSheet({
    visible,
    onClose,
    options,
    pendingId,
    busy,
    error,
    onSelect,
}: OrgSwitcherSheetProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    return (
        <Sheet
            visible={visible}
            onClose={onClose}
            title={translate("navigation.orgSelect")}
            description={translate("navigation.orgsAvailable")}
            closeLabel={translate("navigation.orgFeedbackClose")}
            testID="org-switcher-sheet"
        >
            {options.length === 0 ? (
                <EmptyState title={translate("navigation.orgNone")} testID="org-switcher-empty" />
            ) : (
                <View style={{ gap: spacing.xs }}>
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
                                        <IconChevronRight size={16} color={tokens.popTextMuted} />
                                    )
                                }
                                selected={option.current}
                                disabled={busy}
                                showDivider={index < options.length - 1}
                                onPress={() => {
                                    if (busy) return;
                                    onSelect(option);
                                }}
                            />
                        );
                    })}
                </View>
            )}
            {error === null ? null : (
                <AppText tone="danger" testID="org-switcher-error">
                    {error}
                </AppText>
            )}
        </Sheet>
    );
}

export type OrgSwitcherProps = {
    visible: boolean;
    onClose: () => void;
    currentOrgId: string;
};

export function OrgSwitcher({ visible, onClose, currentOrgId }: OrgSwitcherProps) {
    const { session, memberships, switchOrg, switching } = useSession();
    const { translate } = useI18n();
    const router = useRouter();
    const [pendingId, setPendingId] = useState<string | null>(null);
    const [error, setError] = useState<string | null>(null);
    const options = useMemo(
        () =>
            orgOptions(
                session === null ? null : { orgs: session.orgs, memberships },
                currentOrgId,
            ),
        [session, memberships, currentOrgId],
    );
    const busy = pendingId !== null || switching;

    const close = useCallback(() => {
        if (pendingId !== null) return;
        setError(null);
        onClose();
    }, [pendingId, onClose]);

    const select = useCallback(
        async (option: OrgOption) => {
            if (busy) return;
            if (option.current) {
                setError(null);
                onClose();
                if (option.orgId !== null && option.orgId !== currentOrgId) {
                    router.replace(orgPath(option.orgId, "inbox"));
                }
                return;
            }
            setPendingId(option.tenantId);
            setError(null);
            try {
                const org = await switchOrg(option.tenantId);
                setPendingId(null);
                onClose();
                router.replace(orgPath(org.id, "inbox"));
            } catch (failure) {
                setError(translate(orgSwitchErrorKey(failure)));
                setPendingId(null);
            }
        },
        [busy, currentOrgId, onClose, router, switchOrg, translate],
    );

    return (
        <OrgSwitcherSheet
            visible={visible}
            onClose={close}
            options={options}
            pendingId={pendingId}
            busy={busy}
            error={error}
            onSelect={(option) => {
                void select(option);
            }}
        />
    );
}
