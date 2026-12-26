import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Pressable, View } from "react-native";
import { useRouter } from "expo-router";
import * as Clipboard from "expo-clipboard";
import { getContact, type ContactDetail } from "@console/api/contacts";
import {
    formatContactDate,
    formatContactDateTime,
    formatContactPhone,
} from "@console/contacts/contactFormat";
import { useAvatarSource } from "@console/hooks/useAvatarSource";
import { useI18n } from "../../i18n";
import { IconChevronRight, IconCopy, IconExternalLink, IconMessage } from "../../icons";
import { radii, spacing, useTheme } from "../../theme";
import { AppText, Avatar, Button, EmptyState, IconButton, Screen, Skeleton, Surface } from "../../ui";
import { StartConversationSheet } from "./StartConversationSheet";
import {
    contactChannelName,
    conversationStatusKey,
    copyablePhone,
    hasContactDetails,
    isWebLink,
    openContactLink,
    parseContactDetails,
    recentConversations,
} from "./contactDetailsData";

export type ContactDetailsScreenProps = {
    orgId: string;
    contactId: string;
    onBack: () => void;
};

const COPIED_FEEDBACK_MS = 1500;

function Section({
    title,
    testID,
    children,
}: {
    title: string;
    testID: string;
    children: ReactNode;
}) {
    return (
        <View testID={testID} style={{ gap: spacing.md }}>
            <AppText variant="labelCaps" tone="muted" accessibilityRole="header">
                {title}
            </AppText>
            <Surface tone="card" rounded="card" padding="lg" style={{ gap: spacing.lg }}>
                {children}
            </Surface>
        </View>
    );
}

function Field({ label, value, testID }: { label: string; value: string; testID: string }) {
    return (
        <View style={{ gap: spacing.xs }}>
            <AppText variant="bodySm" tone="muted">
                {label}
            </AppText>
            <AppText testID={testID} variant="bodyMd" tone="primary" selectable>
                {value}
            </AppText>
        </View>
    );
}

function DateFact({
    label,
    value,
    testID,
}: {
    label: string;
    value: string;
    testID: string;
}) {
    if (value === "") return null;
    return (
        <View style={{ gap: 2 }}>
            <AppText variant="labelCaps" tone="muted">
                {label}
            </AppText>
            <AppText testID={testID} variant="bodySm" tone="secondary">
                {value}
            </AppText>
        </View>
    );
}

export function ContactDetailsScreen({ orgId, contactId, onBack }: ContactDetailsScreenProps) {
    const router = useRouter();
    const { translate: t, locale } = useI18n();
    const { tokens } = useTheme();
    const [detail, setDetail] = useState<ContactDetail | null>(null);
    const [loading, setLoading] = useState(true);
    const [reloadToken, setReloadToken] = useState(0);
    const [startOpen, setStartOpen] = useState(false);
    const [copied, setCopied] = useState(false);
    const copyTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

    useEffect(() => {
        if (orgId === "" || contactId === "") {
            setLoading(false);
            return;
        }
        let alive = true;
        setLoading(true);
        getContact(orgId, contactId)
            .then((loaded) => {
                if (!alive) return;
                setDetail(loaded);
                setLoading(false);
            })
            .catch(() => {
                if (!alive) return;
                setLoading(false);
            });
        return () => {
            alive = false;
        };
    }, [orgId, contactId, reloadToken]);

    useEffect(
        () => () => {
            if (copyTimer.current !== undefined) clearTimeout(copyTimer.current);
        },
        [],
    );

    const reload = useCallback(() => setReloadToken((value) => value + 1), []);

    const phoneRaw = copyablePhone(detail?.phone);
    const copyPhone = useCallback(async () => {
        if (phoneRaw === "") return;
        try {
            await Clipboard.setStringAsync(phoneRaw);
            setCopied(true);
            if (copyTimer.current !== undefined) clearTimeout(copyTimer.current);
            copyTimer.current = setTimeout(() => {
                copyTimer.current = undefined;
                setCopied(false);
            }, COPIED_FEEDBACK_MS);
        } catch {
            return;
        }
    }, [phoneRaw]);

    const avatar = useAvatarSource({
        orgId,
        contactId,
        version: detail?.avatar_version ?? null,
    });
    const fields = useMemo(() => parseContactDetails(detail?.details), [detail?.details]);
    const hasFields = hasContactDetails(fields);
    const conversations = recentConversations(detail?.conversations ?? []);

    if (loading && detail === null) {
        return (
            <Screen testID="contact-details" onBack={onBack} backLabel={t("contacts.back")}>
                <View
                    testID="contact-details-loading"
                    accessible
                    accessibilityLabel={t("contacts.loading")}
                    accessibilityState={{ busy: true }}
                    style={{ gap: spacing.lg }}
                >
                    <Skeleton width={72} height={72} radius="avatar" />
                    <Skeleton width={190} height={18} />
                    <Skeleton width="100%" height={96} radius="card" />
                    <Skeleton width="100%" height={96} radius="card" />
                </View>
            </Screen>
        );
    }

    if (detail === null) {
        return (
            <Screen testID="contact-details" onBack={onBack} backLabel={t("contacts.back")}>
                <EmptyState
                    testID="contact-details-error"
                    tone="error"
                    title={t("contacts.loadError")}
                    action={
                        <Button
                            testID="contact-details-retry"
                            variant="secondary"
                            size="sm"
                            onPress={reload}
                        >
                            {t("contacts.retry")}
                        </Button>
                    }
                    secondaryActions={
                        <Button
                            testID="contact-details-error-back"
                            variant="subtle"
                            size="sm"
                            onPress={onBack}
                        >
                            {t("contacts.back")}
                        </Button>
                    }
                />
            </Screen>
        );
    }

    const name = detail.name.trim() === "" ? "—" : detail.name;
    const phoneFormatted = formatContactPhone(phoneRaw);

    return (
        <>
        <Screen testID="contact-details" onBack={onBack} backLabel={t("contacts.back")}>
            <Surface
                testID="contact-hero"
                tone="card"
                rounded="card"
                padding="xl"
                style={{ gap: spacing.lg }}
            >
                <View style={{ flexDirection: "row", alignItems: "center", gap: spacing.lg }}>
                    <Avatar
                        testID="contact-detail-avatar"
                        name={name}
                        imageSource={avatar === null ? undefined : { uri: avatar }}
                        size={72}
                    />
                    <View style={{ flex: 1, minWidth: 0, gap: spacing.sm }}>
                        <AppText
                            testID="contact-detail-name"
                            variant="titleMd"
                            tone="primary"
                            numberOfLines={2}
                        >
                            {name}
                        </AppText>
                        {phoneFormatted === "" ? null : (
                            <View
                                style={{
                                    flexDirection: "row",
                                    alignItems: "center",
                                    flexWrap: "wrap",
                                    gap: spacing.xs,
                                }}
                            >
                                <AppText
                                    testID="contact-detail-phone"
                                    variant="bodyMd"
                                    tone="secondary"
                                    selectable
                                >
                                    {phoneFormatted}
                                </AppText>
                                <IconButton
                                    testID="contact-copy-phone"
                                    label={t("contacts.copyPhone")}
                                    variant="ghost"
                                    onPress={() => {
                                        void copyPhone();
                                    }}
                                >
                                    <IconCopy size={16} />
                                </IconButton>
                                {copied ? (
                                    <AppText testID="contact-copied" variant="bodySm" tone="success">
                                        {t("contacts.copied")}
                                    </AppText>
                                ) : null}
                            </View>
                        )}
                    </View>
                </View>
                <Button
                    testID="contact-new-conversation"
                    variant="primary"
                    icon={<IconMessage size={16} />}
                    fullWidth
                    onPress={() => setStartOpen(true)}
                >
                    {t("contacts.newConversation")}
                </Button>
            </Surface>

            {hasFields ? (
                <Section title={t("contacts.about")} testID="contact-about">
                    {fields.about === "" ? null : (
                        <Field
                            testID="contact-field-note"
                            label={t("contacts.fieldNote")}
                            value={fields.about}
                        />
                    )}
                    {fields.email === "" ? null : (
                        <Field
                            testID="contact-field-email"
                            label={t("contacts.fieldEmail")}
                            value={fields.email}
                        />
                    )}
                    {fields.websites.length === 0 ? null : (
                        <View style={{ gap: spacing.xs }}>
                            <AppText variant="bodySm" tone="muted">
                                {t("contacts.fieldWebsite")}
                            </AppText>
                            {fields.websites.map((website, index) => {
                                const link = isWebLink(website);
                                if (!link) {
                                    return (
                                        <AppText
                                            key={`${website}-${index}`}
                                            testID={`contact-website-text-${index}`}
                                            variant="bodyMd"
                                            tone="primary"
                                            selectable
                                        >
                                            {website}
                                        </AppText>
                                    );
                                }
                                return (
                                    <Pressable
                                        key={`${website}-${index}`}
                                        testID={`contact-website-${index}`}
                                        accessibilityRole="link"
                                        accessibilityLabel={website}
                                        onPress={() => {
                                            void openContactLink(website);
                                        }}
                                        style={({ pressed }) => ({
                                            minHeight: 44,
                                            flexDirection: "row",
                                            alignItems: "center",
                                            gap: spacing.sm,
                                            borderRadius: radii.item,
                                            backgroundColor: pressed
                                                ? tokens.popSurfaceHover
                                                : "transparent",
                                        })}
                                    >
                                        <AppText
                                            variant="bodyMd"
                                            style={{ color: tokens.pophAccentInk, flex: 1 }}
                                        >
                                            {website}
                                        </AppText>
                                        <IconExternalLink
                                            size={14}
                                            color={tokens.popTextMuted}
                                        />
                                    </Pressable>
                                );
                            })}
                        </View>
                    )}
                    {fields.description === "" ? null : (
                        <Field
                            testID="contact-field-description"
                            label={t("contacts.fieldDescription")}
                            value={fields.description}
                        />
                    )}
                </Section>
            ) : null}

            {detail.origins.length === 0 ? null : (
                <Section title={t("contacts.channels")} testID="contact-channels">
                    {detail.origins.map((origin, index) => {
                        const channelName = origin.label.trim() || origin.kind;
                        const usedName = origin.name?.trim() ?? "";
                        const first = formatContactDate(origin.first_contact_at, locale);
                        const last = formatContactDate(origin.last_contact_at, locale);
                        return (
                            <View
                                key={`${channelName}-${index}`}
                                testID={`contact-origin-${index}`}
                                style={{ gap: spacing.sm }}
                            >
                                <AppText
                                    testID={`contact-origin-label-${index}`}
                                    variant="labelMd"
                                    tone="primary"
                                >
                                    {channelName}
                                </AppText>
                                {usedName === "" ? null : (
                                    <View
                                        style={{
                                            flexDirection: "row",
                                            alignItems: "center",
                                            gap: spacing.sm,
                                        }}
                                    >
                                        <AppText variant="bodySm" tone="muted">
                                            {t("contacts.usedName")}
                                        </AppText>
                                        <AppText
                                            testID={`contact-origin-name-${index}`}
                                            variant="bodySm"
                                            tone="secondary"
                                            style={{ flex: 1 }}
                                        >
                                            {usedName}
                                        </AppText>
                                    </View>
                                )}
                                <View style={{ flexDirection: "row", flexWrap: "wrap", gap: spacing.xl }}>
                                    <DateFact
                                        testID={`contact-origin-first-${index}`}
                                        label={t("contacts.firstContact")}
                                        value={first}
                                    />
                                    <DateFact
                                        testID={`contact-origin-last-${index}`}
                                        label={t("contacts.lastContact")}
                                        value={last}
                                    />
                                </View>
                            </View>
                        );
                    })}
                </Section>
            )}

            <Section title={t("contacts.recentConversations")} testID="contact-recent">
                {conversations.length === 0 ? (
                    <AppText testID="contact-no-conversations" variant="bodySm" tone="muted">
                        {t("contacts.noConversations")}
                    </AppText>
                ) : (
                    conversations.map((conversation) => {
                        const channelName = contactChannelName(detail.origins, conversation, t);
                        const statusKey = conversationStatusKey(conversation.status);
                        const statusLabel =
                            statusKey === null ? conversation.status : t(statusKey);
                        const stamp = formatContactDateTime(
                            conversation.last_message_at ?? conversation.created_at,
                            locale,
                        );
                        const secondary =
                            stamp === "" ? statusLabel : `${statusLabel} · ${stamp}`;
                        return (
                            <Pressable
                                key={conversation.id}
                                testID={`contact-conversation-${conversation.id}`}
                                accessibilityRole="button"
                                accessibilityLabel={`${channelName}, ${secondary}`}
                                onPress={() =>
                                    router.push(
                                        `/orgs/${encodeURIComponent(orgId)}/inbox/${encodeURIComponent(
                                            conversation.id,
                                        )}`,
                                    )
                                }
                                style={({ pressed }) => ({
                                    minHeight: 44,
                                    flexDirection: "row",
                                    alignItems: "center",
                                    gap: spacing.md,
                                    borderRadius: radii.item,
                                    backgroundColor: pressed
                                        ? tokens.popSurfaceHover
                                        : "transparent",
                                })}
                            >
                                <View style={{ flex: 1, minWidth: 0, gap: 2 }}>
                                    <AppText
                                        testID={`contact-conversation-channel-${conversation.id}`}
                                        variant="labelMd"
                                        tone="primary"
                                        numberOfLines={1}
                                    >
                                        {channelName}
                                    </AppText>
                                    <AppText variant="bodySm" tone="muted" numberOfLines={1}>
                                        {secondary}
                                    </AppText>
                                </View>
                                <IconChevronRight size={16} color={tokens.popTextMuted} />
                            </Pressable>
                        );
                    })
                )}
            </Section>

            <AppText
                testID="contact-updated-at"
                variant="bodySm"
                tone="muted"
                style={{ textAlign: "center" }}
            >
                {t("contacts.updatedAt", {
                    date: formatContactDateTime(detail.updated_at, locale),
                })}
            </AppText>
        </Screen>
        <StartConversationSheet
            orgId={orgId}
            contactId={contactId}
            contactName={detail.name}
            visible={startOpen}
            onClose={() => setStartOpen(false)}
        />
        </>
    );
}
