import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Pressable, View } from "react-native";
import { useRouter } from "expo-router";
import { platform } from "@console/platform";
import { ApiError } from "@console/api/client";
import {
    listContactChannels,
    startContactConversation,
    type ContactChannel,
} from "@console/api/contacts";
import { newClientMessageId } from "@console/components/inbox/conversationData";
import { useI18n } from "../../i18n";
import Svg, { Path } from "react-native-svg";
import { contactChannel, type contactOrigin } from "@console/contacts/contactOrigin";
import { focusRing, useFocusRing } from "../../ui/focus";
import { IconMessage } from "../../icons";
import { controlBackground, radii, sizes, spacing, useTheme } from "../../theme";
import { AppText, Button, EmptyState, SelectionMark, Sheet, Skeleton, Surface, TextField } from "../../ui";

export type StartConversationSheetProps = {
    orgId: string;
    contactId: string;
    contactName?: string;
    visible: boolean;
    onClose: () => void;
    onStarted?: (conversationId: string) => void;
};

export type ChannelAction = "send" | "open" | "blocked";

type FallbackConversation = {
    integrationId: string;
    conversationId: string;
};

type RetryPayload = {
    integrationId: string;
    text: string;
    clientMessageId: string;
    personal: boolean;
};

function hasText(value: string | null | undefined): value is string {
    return typeof value === "string" && value.trim() !== "";
}

export function startChannelAction(channel: ContactChannel): ChannelAction {
    if (hasText(channel.open_conversation_id)) return "open";
    return channel.available ? "send" : "blocked";
}

export function contactConversationPath(
    orgId: string,
    conversationId: string,
    personal: boolean,
): string {
    const base = `/orgs/${encodeURIComponent(orgId)}`;
    return personal
        ? `${base}/internal/line/${encodeURIComponent(conversationId)}`
        : `${base}/inbox/${encodeURIComponent(conversationId)}`;
}

function isDefinitiveFailure(failure: ApiError): boolean {
    if (failure.status === 0) return false;
    if (failure.status === 403 || failure.status === 404 || failure.status === 400) return true;
    if (failure.code === "channel_check_failed") return false;
    return (
        failure.code === "conversation_exists" ||
        failure.code === "channel_disconnected" ||
        failure.code === "not_on_channel" ||
        failure.code === "not_compatible" ||
        failure.code === "idempotency_conflict"
    );
}

export function IntegrationLabel({
    origin,
    testID,
}: {
    origin: ReturnType<typeof contactOrigin>;
    testID?: string;
}) {
    const { tokens, mode } = useTheme();
    const whatsapp = origin.icon === "whatsapp";
    const color = mode === "light"
        ? whatsapp ? tokens.popSuccessTextCard : tokens.popTextMutedCard
        : whatsapp ? tokens.popSuccess : tokens.popTextMuted;
    return (
        <View style={{ flexDirection: "row", alignItems: "center", gap: spacing.sm }}>
            <View aria-hidden importantForAccessibility="no-hide-descendants">
                {whatsapp ? (
                    <Svg width={18} height={18} viewBox="0 0 24 24" fill="none">
                        <Path
                            d="M7 20.2 2.5 21.5 3.8 17A9.5 9.5 0 1 1 7 20.2Z"
                            stroke={color}
                            strokeWidth={1.8}
                            strokeLinejoin="round"
                        />
                        <Path
                            d="M8 6.8q.9-.5 1.4.4l1 2.3q.2.5-.9 1.6a8 8 0 0 0 3.6 3.4l1.2-1.4q.3-.3.8-.1l2.2 1.1q.6.3.2 1.5-1 2.3-4 1.2-4.3-1.6-6.4-6Q6 8.4 8 6.8Z"
                            fill={color}
                        />
                    </Svg>
                ) : <IconMessage size={18} color={color} />}
            </View>
            <AppText testID={testID} variant="titleSm" style={{ color, flexShrink: 1 }}>
                {origin.text}
            </AppText>
        </View>
    );
}

type ChannelOptionProps = {
    channel: ContactChannel;
    active: boolean;
    disabled: boolean;
    reason: string | null;
    onPress: () => void;
};

function ChannelOption({ channel, active, disabled, reason, onPress }: ChannelOptionProps) {
    const { tokens, mode } = useTheme();
    const { translate: t } = useI18n();
    const { keyboardFocused, focusHandlers } = useFocusRing();
    const option = contactChannel({
        kind: channel.kind,
        label: channel.label,
        identifier: channel.primary_identifier,
        ownerType: channel.owner_kind === "agent" ? "assistant"
            : channel.owner_kind === "member" ? "user" : null,
        ownerName: channel.owner_display_name,
        connectionState: channel.connection_state,
    }, t);
    const rest = controlBackground("card", mode, "rest");
    const activeBackground = controlBackground("card", mode, "active");
    return (
        <Pressable
            testID={`start-conversation-channel-${channel.integration_id}`}
            accessibilityRole="radio"
            accessibilityLabel={option.accessibilityLabel}
            onFocus={focusHandlers.onFocus}
            onBlur={focusHandlers.onBlur}
            onPressIn={focusHandlers.onPointerDown}
            accessibilityHint={reason ?? undefined}
            accessibilityState={{ checked: active, disabled }}
            disabled={disabled}
            onPress={() => {
                if (disabled) return;
                onPress();
            }}
            style={({ pressed }) => ({
                minHeight: sizes.minTapTarget,
                flexDirection: "row",
                alignItems: "center",
                gap: spacing.md,
                paddingVertical: spacing.md,
                paddingHorizontal: spacing.lg,
                borderRadius: radii.item,
                backgroundColor: active || (pressed && !disabled) ? activeBackground : rest,
                ...focusRing(keyboardFocused, tokens),
            })}
        >
            <View style={{ flex: 1, minWidth: 0, gap: spacing.xs }}>
                <IntegrationLabel
                    origin={hasText(channel.primary_identifier) ? option : { ...option, text: option.type }}
                />
                <AppText variant="titleSm">{option.identifier}</AppText>
                <AppText variant="bodyMd" tone="secondary">{option.owner}</AppText>
                <AppText variant="bodySm" tone="mutedCard">{option.connection}</AppText>
                {reason === null ? null : (
                    <AppText variant="bodySm" tone="secondary">
                        {reason}
                    </AppText>
                )}
            </View>
            <SelectionMark
                testID={`start-conversation-channel-mark-${channel.integration_id}`}
                checked={active}
                shape="round"
                size={20}
                disabled={disabled}
            />
        </Pressable>
    );
}

export function StartConversationSheet({
    orgId,
    contactId,
    contactName,
    visible,
    onClose,
    onStarted,
}: StartConversationSheetProps) {
    const { translate: t } = useI18n();
    const router = useRouter();
    const [channels, setChannels] = useState<ContactChannel[]>([]);
    const [channelsStatus, setChannelsStatus] = useState<"loading" | "ready" | "error">("loading");
    const [channelsError, setChannelsError] = useState<unknown>(null);
    const [selectedId, setSelectedId] = useState<string | null>(null);
    const [text, setText] = useState("");
    const [errorMessage, setErrorMessage] = useState<string | null>(null);
    const [blockedChannelId, setBlockedChannelId] = useState<string | null>(null);
    const [fallbackConversation, setFallbackConversation] = useState<FallbackConversation | null>(
        null,
    );
    const [sending, setSending] = useState(false);
    const [clientMessageId, setClientMessageId] = useState(() => newClientMessageId());
    const sendingRef = useRef(false);
    const definitiveRef = useRef(false);
    const navigatedRef = useRef(false);
    const loadControllerRef = useRef<AbortController | null>(null);
    const requestTokenRef = useRef(0);
    const retryPayloadRef = useRef<RetryPayload | null>(null);
    const retryPendingRef = useRef(false);
    const focusHandlerRef = useRef<() => void>(() => undefined);

    const loadChannels = useCallback(() => {
        loadControllerRef.current?.abort();
        const controller = new AbortController();
        loadControllerRef.current = controller;
        setChannelsStatus("loading");
        setChannelsError(null);
        listContactChannels(orgId, contactId, { signal: controller.signal })
            .then((items) => {
                if (controller.signal.aborted) return;
                setChannels(items);
                setChannelsStatus("ready");
                setSelectedId((current) => {
                    if (
                        current !== null &&
                        items.some(
                            (channel) =>
                                channel.integration_id === current &&
                                startChannelAction(channel) !== "blocked",
                        )
                    ) {
                        return current;
                    }
                    const usable = items.filter(
                        (channel) => startChannelAction(channel) !== "blocked",
                    );
                    return usable.length === 1 ? (usable[0]?.integration_id ?? null) : null;
                });
            })
            .catch((failure: unknown) => {
                if (controller.signal.aborted) return;
                setChannelsStatus("error");
                setChannelsError(failure);
            });
    }, [orgId, contactId]);

    useEffect(() => {
        if (!visible) {
            loadControllerRef.current?.abort();
            requestTokenRef.current += 1;
            sendingRef.current = false;
            return;
        }
        setText("");
        setErrorMessage(null);
        setBlockedChannelId(null);
        setFallbackConversation(null);
        setSelectedId(null);
        setChannels([]);
        setChannelsStatus("loading");
        setChannelsError(null);
        setSending(false);
        sendingRef.current = false;
        definitiveRef.current = false;
        navigatedRef.current = false;
        retryPayloadRef.current = null;
        retryPendingRef.current = false;
        setClientMessageId(newClientMessageId());
        loadChannels();
        return () => {
            loadControllerRef.current?.abort();
            requestTokenRef.current += 1;
            sendingRef.current = false;
        };
    }, [visible, orgId, contactId, loadChannels]);

    useEffect(() => {
        if (!visible) return;
        return platform().appFocus.subscribe(() => focusHandlerRef.current());
    }, [visible]);

    const channelsView = channels.map((channel) => ({
        channel,
        action: startChannelAction(channel),
    }));
    const selectedEntry =
        channelsView.find((entry) => entry.channel.integration_id === selectedId) ?? null;
    const selected = selectedEntry?.channel ?? null;

    let effectiveAction: ChannelAction | "none" = "none";
    let openConversationId: string | null = null;
    if (selectedEntry !== null) {
        if (blockedChannelId === selectedEntry.channel.integration_id) {
            effectiveAction = "blocked";
        } else if (selectedEntry.action === "open") {
            effectiveAction = "open";
            openConversationId = selectedEntry.channel.open_conversation_id?.trim() ?? null;
        } else if (
            fallbackConversation !== null &&
            fallbackConversation.integrationId === selectedEntry.channel.integration_id
        ) {
            effectiveAction = "open";
            openConversationId = fallbackConversation.conversationId;
        } else {
            effectiveAction = selectedEntry.action;
        }
    }

    function channelReason(channel: ContactChannel, action: ChannelAction): string | null {
        if (hasText(channel.open_conversation_id)) return t("contacts.errConversationExists");
        if (action === "send") return null;
        switch (channel.reason) {
            case "conversation_exists":
                return t("contacts.errConversationExists");
            case "channel_disconnected":
                return t("contacts.errChannelDisconnected");
            case "not_on_channel":
                return t("contacts.errNotOnChannel");
            case "not_compatible":
                return t("contacts.errNotCompatible");
            default:
                return t("contacts.errGeneric");
        }
    }

    function regenerateIdForChange() {
        if (definitiveRef.current) {
            definitiveRef.current = false;
            setClientMessageId(newClientMessageId());
        }
    }

    function updateText(next: string) {
        if (sendingRef.current) return;
        setText(next);
        if (errorMessage !== null) setErrorMessage(null);
        retryPayloadRef.current = null;
        retryPendingRef.current = false;
        regenerateIdForChange();
    }

    function changeChannel(integrationId: string) {
        if (sendingRef.current) return;
        setSelectedId(integrationId);
        setErrorMessage(null);
        setBlockedChannelId(null);
        setFallbackConversation(null);
        retryPayloadRef.current = null;
        retryPendingRef.current = false;
        regenerateIdForChange();
    }

    function openConversation(conversationId: string, personal: boolean) {
        onClose();
        router.push(contactConversationPath(orgId, conversationId, personal));
    }

    function requestClose() {
        if (sendingRef.current) return;
        onClose();
    }

    function applyFailure(failure: unknown, payload: RetryPayload): boolean {
        const integrationId = payload.integrationId;
        if (!(failure instanceof ApiError)) {
            setErrorMessage(t("contacts.errGeneric"));
            return true;
        }
        const details =
            typeof failure.details === "object" && failure.details !== null
                ? (failure.details as Record<string, unknown>)
                : {};
        if (isDefinitiveFailure(failure)) definitiveRef.current = true;
        if (failure.status === 404) {
            setErrorMessage(t("contacts.errNotFound"));
            setBlockedChannelId(integrationId);
            return false;
        }
        if (failure.status === 403) {
            setErrorMessage(t("contacts.errForbidden"));
            setBlockedChannelId(integrationId);
            return false;
        }
        switch (failure.code) {
            case "conversation_exists": {
                setErrorMessage(t("contacts.errConversationExists"));
                const conversationId = details["conversation_id"];
                if (typeof conversationId === "string" && conversationId.trim() !== "") {
                    setFallbackConversation({
                        integrationId,
                        conversationId: conversationId.trim(),
                    });
                } else {
                    setBlockedChannelId(integrationId);
                }
                return false;
            }
            case "channel_disconnected":
                setErrorMessage(t("contacts.errChannelDisconnected"));
                setBlockedChannelId(integrationId);
                return false;
            case "not_on_channel":
                setErrorMessage(t("contacts.errNotOnChannel"));
                setBlockedChannelId(integrationId);
                return false;
            case "not_compatible":
                setErrorMessage(t("contacts.errNotCompatible"));
                setBlockedChannelId(integrationId);
                return false;
            case "idempotency_conflict":
                setErrorMessage(t("contacts.errIdempotencyConflict"));
                return false;
            case "channel_check_failed":
                setErrorMessage(t("contacts.errChannelCheckFailed"));
                return true;
            default:
                setErrorMessage(
                    failure.status === 0 ? t("contacts.offline") : t("contacts.errGeneric"),
                );
                return failure.status === 0 || failure.status >= 500;
        }
    }

    async function sendRequest(payload: RetryPayload, automatic: boolean) {
        if (!automatic && sendingRef.current) return;
        const token = requestTokenRef.current + 1;
        requestTokenRef.current = token;
        sendingRef.current = true;
        setSending(true);
        if (!automatic) setErrorMessage(null);
        retryPayloadRef.current = payload;
        retryPendingRef.current = false;
        try {
            const started = await startContactConversation(orgId, contactId, {
                integration_id: payload.integrationId,
                text: payload.text,
                client_message_id: payload.clientMessageId,
            });
            if (!navigatedRef.current) {
                navigatedRef.current = true;
                definitiveRef.current = false;
                retryPayloadRef.current = null;
                retryPendingRef.current = false;
                onStarted?.(started.conversation_id);
                openConversation(started.conversation_id, payload.personal);
            }
        } catch (failure) {
            if (token !== requestTokenRef.current || navigatedRef.current) return;
            const retryable = applyFailure(failure, payload);
            if (retryable) {
                retryPayloadRef.current = payload;
                retryPendingRef.current = true;
            } else {
                retryPayloadRef.current = null;
                retryPendingRef.current = false;
            }
        } finally {
            if (token === requestTokenRef.current) {
                sendingRef.current = false;
                setSending(false);
            }
        }
    }

    function submit() {
        if (sendingRef.current || selected === null) return;
        if (effectiveAction !== "send" || text.trim() === "") return;
        void sendRequest(
            {
                integrationId: selected.integration_id,
                text: text.trim(),
                clientMessageId,
                personal: selected.personal,
            },
            false,
        );
    }

    focusHandlerRef.current = () => {
        if (!visible) return;
        const payload = retryPayloadRef.current;
        if (payload === null) return;
        if (channelsStatus !== "ready") return;
        if (text.trim() !== payload.text) return;
        const channel = channels.find(
            (candidate) => candidate.integration_id === payload.integrationId,
        );
        if (channel === undefined || startChannelAction(channel) !== "send") return;
        if (!sendingRef.current && !retryPendingRef.current) return;
        void sendRequest(payload, true);
    };

    let body: ReactNode;
    const loadingChannels = channelsStatus === "loading";
    const channelsNotFound =
        channelsStatus === "error" &&
        channelsError instanceof ApiError &&
        channelsError.status === 404;
    const channelsForbidden =
        channelsStatus === "error" &&
        channelsError instanceof ApiError &&
        channelsError.status === 403;

    if (loadingChannels) {
        body = (
            <View
                testID="start-conversation-loading"
                accessible
                accessibilityLabel={t("contacts.loadingChannels")}
                accessibilityState={{ busy: true }}
                style={{ gap: spacing.md }}
            >
                <Skeleton width="46%" height={13} />
                <Skeleton width="100%" height={44} radius="item" />
                <Skeleton width="100%" height={88} radius="button" />
            </View>
        );
    } else if (channelsNotFound) {
        body = (
            <EmptyState
                testID="start-conversation-not-found"
                tone="error"
                title={t("contacts.errNotFound")}
                action={
                    <Button
                        testID="start-conversation-not-found-back"
                        variant="secondary"
                        size="sm"
                        onPress={requestClose}
                    >
                        {t("contacts.back")}
                    </Button>
                }
            />
        );
    } else if (channelsForbidden) {
        body = (
            <EmptyState
                testID="start-conversation-forbidden"
                tone="error"
                title={t("contacts.errForbidden")}
                action={
                    <Button
                        testID="start-conversation-forbidden-back"
                        variant="secondary"
                        size="sm"
                        onPress={requestClose}
                    >
                        {t("contacts.back")}
                    </Button>
                }
            />
        );
    } else if (channelsStatus === "error") {
        body = (
            <EmptyState
                testID="start-conversation-channels-error"
                tone="error"
                title={t("contacts.channelsError")}
                action={
                    <Button
                        testID="start-conversation-channels-retry"
                        variant="secondary"
                        size="sm"
                        onPress={loadChannels}
                    >
                        {t("contacts.retry")}
                    </Button>
                }
            />
        );
    } else if (channels.length === 0) {
        body = (
            <EmptyState
                testID="start-conversation-empty"
                icon={<IconMessage size={22} />}
                title={t("contacts.noChannels")}
            />
        );
    } else {
        body = (
            <>
                {errorMessage === null ? null : (
                    <View
                        testID="start-conversation-error"
                        role="alert"
                        accessibilityLiveRegion="assertive"
                    >
                        <Surface tone="danger" rounded="card" padding="lg">
                            <AppText variant="bodySm" tone="danger">
                                {errorMessage}
                            </AppText>
                        </Surface>
                    </View>
                )}
                <View style={{ gap: spacing.sm }}>
                    <AppText variant="labelMd" tone="secondary">
                        {t("contacts.chooseChannel")}
                    </AppText>
                    <View
                        accessibilityRole="radiogroup"
                        accessibilityLabel={t("contacts.chooseChannel")}
                        style={{ gap: spacing.md, padding: spacing.xs }}
                    >
                        {channelsView.map(({ channel, action }) => (
                            <ChannelOption
                                key={channel.integration_id}
                                channel={channel}
                                active={selectedId === channel.integration_id}
                                disabled={
                                    sending ||
                                    action === "blocked" ||
                                    blockedChannelId === channel.integration_id
                                }
                                reason={channelReason(channel, action)}
                                onPress={() => changeChannel(channel.integration_id)}
                            />
                        ))}
                    </View>
                </View>
                {effectiveAction === "send" || text !== "" ? (
                    <TextField
                        testID="start-conversation-text"
                        style={{ marginHorizontal: spacing.xs }}
                        label={t("contacts.messageLabel")}
                        placeholder={t("contacts.messagePlaceholder")}
                        value={text}
                        onChangeText={updateText}
                        disabled={sending || effectiveAction !== "send"}
                        multiline
                        numberOfLines={3}
                        accessibilityLabel={t("contacts.messageLabel")}
                    />
                ) : null}
            </>
        );
    }

    let footer: ReactNode;
    if (
        channelsStatus === "ready" &&
        selected !== null &&
        effectiveAction === "open" &&
        openConversationId !== null
    ) {
        const conversationId = openConversationId;
        footer = (
            <Button
                testID="start-conversation-open"
                fullWidth
                style={{ width: "100%" }}
                variant="primary"
                icon={<IconMessage size={16} />}
                onPress={() => openConversation(conversationId, selected.personal)}
            >
                {t("contacts.openConversation")}
            </Button>
        );
    } else if (channelsStatus === "ready" && effectiveAction === "send") {
        footer = (
            <Button
                testID="start-conversation-send"
                fullWidth
                style={{ width: "100%" }}
                variant="primary"
                loading={sending}
                disabled={sending || text.trim() === ""}
                onPress={submit}
            >
                {sending ? t("contacts.sending") : t("contacts.send")}
            </Button>
        );
    }

    return (
        <Sheet
            visible={visible}
            onClose={requestClose}
            title={t("contacts.newConversation")}
            closeLabel={t("contacts.closeDialog")}
            testID="contact-start-conversation"
            footer={footer}
        >
            {hasText(contactName) ? (
                <AppText variant="titleSm" tone="secondary" numberOfLines={2}>{contactName}</AppText>
            ) : null}
            {body}
        </Sheet>
    );
}
