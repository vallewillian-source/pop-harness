import { View } from "react-native";
import type { ActiveContactExisting } from "@console/api/activeContact";
import { useI18n } from "../../i18n";
import { IconInfo } from "../../icons";
import { radii, spacing, useTheme } from "../../theme";
import { AppText, Avatar, Button, DepartmentSeal, Surface, Tag } from "../../ui";
import { shortNameOf } from "./activeContactView";

export type ActiveContactExistingAction = "primary" | "separate" | null;

export type ActiveContactExistingCardProps = {
    existing: ActiveContactExisting;
    contactName: string;
    phone: string;
    separateAllowed: boolean;
    pending: ActiveContactExistingAction;
    onPrimary: () => void;
    onSeparate: () => void;
};

export function ActiveContactExistingCard({
    existing,
    contactName,
    phone,
    separateAllowed,
    pending,
    onPrimary,
    onSeparate,
}: ActiveContactExistingCardProps) {
    const { translate: t } = useI18n();
    const { tokens, fontFamilies } = useTheme();
    const personal = existing.scope === "personal";
    const department = existing.department ?? null;
    const departmentName = department?.name ?? "";
    const attendant = existing.attended_by ?? null;
    const attended = attendant !== null && existing.status !== "closed";
    const attendantName = attendant?.name?.trim() ?? "";
    const openStatus = existing.status !== "closed";
    let takeoverHint: string | null = null;
    if (attended && attendantName !== "") {
        takeoverHint =
            attendant?.kind === "agent"
                ? t("activeContact.takeoverHintAssistant", { name: attendantName })
                : t("activeContact.takeoverHint", {
                      name: attendantName,
                      shortName: shortNameOf(attendantName),
                  });
    }
    const primaryLabel = personal
        ? t("activeContact.open")
        : attended
          ? t("activeContact.takeover")
          : departmentName !== ""
            ? t("activeContact.reopenAndTakeover", { department: departmentName })
            : t("activeContact.open");
    const busy = pending !== null;
    return (
        <View
            testID="active-contact-existing-card"
            style={{
                gap: spacing.md,
                padding: 14,
                borderRadius: radii.card,
                backgroundColor: tokens.popSurfaceGlass,
            }}
        >
            <View
                style={{
                    flexDirection: "row",
                    alignItems: "center",
                    gap: 10,
                    minHeight: 36,
                }}
            >
                <Avatar name={contactName} size={36} />
                <View style={{ flex: 1, minWidth: 0, gap: 1 }}>
                    <AppText
                        variant="bodyMd"
                        tone="primary"
                        numberOfLines={1}
                        style={{ fontFamily: fontFamilies.sansSemibold }}
                    >
                        {contactName}
                    </AppText>
                    {phone === "" ? null : (
                        <AppText
                            variant="monoBody"
                            style={{ fontSize: 11.5, lineHeight: 15, color: tokens.popTextMuted }}
                            numberOfLines={1}
                        >
                            {phone}
                        </AppText>
                    )}
                </View>
            </View>
            <View
                style={{
                    flexDirection: "row",
                    alignItems: "center",
                    flexWrap: "wrap",
                    gap: spacing.md,
                }}
            >
                {personal ? (
                    <Tag
                        testID="active-contact-personal-tag"
                        tier="quiet"
                        accessibilityLabel={t("activeContact.personalTagAria")}
                    >
                        {t("activeContact.personalTag")}
                    </Tag>
                ) : department !== null ? (
                    <View style={{ flexDirection: "row", alignItems: "center", gap: spacing.sm }}>
                        <DepartmentSeal
                            id={department.id}
                            name={department.name}
                            size={20}
                            decorative
                        />
                        <AppText variant="bodySm" tone="secondary">
                            {department.name}
                        </AppText>
                    </View>
                ) : null}
                <View style={{ flexDirection: "row", alignItems: "center", gap: spacing.sm }}>
                    <View
                        style={{
                            width: 6,
                            height: 6,
                            borderRadius: radii.full,
                            backgroundColor: openStatus ? tokens.popSuccess : tokens.popTextMuted,
                        }}
                    />
                    <AppText variant="bodySm" tone="secondary">
                        {t(openStatus ? "activeContact.statusOpen" : "activeContact.statusClosed")}
                    </AppText>
                </View>
            </View>
            {takeoverHint === null ? null : (
                <Surface tone="info" rounded="button" padding="lg">
                    <View
                        testID="active-contact-takeover-hint"
                        style={{ flexDirection: "row", alignItems: "flex-start", gap: spacing.md }}
                    >
                        <View style={{ paddingTop: 2 }}>
                            <IconInfo size={14} color={tokens.popInfoStrong} />
                        </View>
                        <AppText
                            variant="bodySm"
                            tone="secondary"
                            style={{ flex: 1, minWidth: 0, lineHeight: 17 }}
                        >
                            {takeoverHint}
                        </AppText>
                    </View>
                </Surface>
            )}
            <Button
                testID="active-contact-existing-primary"
                variant="primary"
                fullWidth
                loading={pending === "primary"}
                disabled={busy}
                onPress={onPrimary}
            >
                {primaryLabel}
            </Button>
            {separateAllowed ? (
                <>
                    <Button
                        testID="active-contact-existing-separate"
                        variant="secondary"
                        fullWidth
                        loading={pending === "separate"}
                        disabled={busy}
                        onPress={onSeparate}
                    >
                        {t("activeContact.separate")}
                    </Button>
                    <AppText
                        testID="active-contact-separate-hint"
                        variant="bodySm"
                        tone="muted"
                    >
                        {t("activeContact.separateHint")}
                    </AppText>
                </>
            ) : null}
        </View>
    );
}
