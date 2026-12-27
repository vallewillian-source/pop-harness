import { useCallback, useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import {
    IconMessage,
    SofaBanner,
    SofaButton,
    SofaField,
    SofaModal,
    SofaRadio,
    SofaSkeleton,
    SofaTextarea,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import {
    listContactChannels,
    startContactConversation,
    type ContactChannel,
} from "../../api/contacts";
import { useI18n } from "../../i18n";
import { ContactChannelLabel } from "./ContactChannelLabel";
import { ContactOfflineState, ContactEmptyState, ContactErrorState, ContactNotFoundState } from "./ContactStates";
import "../../styles/contacts.css";

export type StartConversationDialogProps = {
    orgId: string;
    contactId: string;
    contactName?: string;
    open: boolean;
    onClose: () => void;
    onStarted?: (conversationId: string) => void;
};

type ChannelAction = "send" | "open" | "blocked";

type FallbackConversation = {
    integrationId: string;
    conversationId: string;
};

function hasText(value: string | null | undefined): value is string {
    return typeof value === "string" && value.trim() !== "";
}

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

export function startChannelAction(channel: ContactChannel): ChannelAction {
    if (hasText(channel.open_conversation_id)) return "open";
    return channel.available ? "send" : "blocked";
}

export function contactConversationPath(orgId: string, conversationId: string, personal: boolean): string {
    const base = `/orgs/${encodeURIComponent(orgId)}/inbox`;
    return personal
        ? `${base}/internal/line/${encodeURIComponent(conversationId)}`
        : `${base}/${encodeURIComponent(conversationId)}`;
}

function newClientMessageId(): string {
    const cryptoApi = globalThis.crypto;
    if (cryptoApi !== undefined && typeof cryptoApi.randomUUID === "function") {
        return cryptoApi.randomUUID();
    }
    const bytes = new Uint8Array(16);
    if (cryptoApi !== undefined && typeof cryptoApi.getRandomValues === "function") {
        cryptoApi.getRandomValues(bytes);
    } else {
        for (let index = 0; index < bytes.length; index += 1) {
            bytes[index] = Math.floor(Math.random() * 256);
        }
    }
    return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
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

export function StartConversationDialog({
    orgId,
    contactId,
    contactName,
    open,
    onClose,
    onStarted,
}: StartConversationDialogProps) {
    const { translate: t } = useI18n();
    const navigate = useNavigate();
    const [channels, setChannels] = useState<ContactChannel[]>([]);
    const [channelsStatus, setChannelsStatus] = useState<"loading" | "ready" | "error">("loading");
    const [channelsError, setChannelsError] = useState<unknown>(null);
    const [selectedId, setSelectedId] = useState<string | null>(null);
    const [text, setText] = useState("");
    const [errorMessage, setErrorMessage] = useState<string | null>(null);
    const [blockedChannelId, setBlockedChannelId] = useState<string | null>(null);
    const [fallbackConversation, setFallbackConversation] = useState<FallbackConversation | null>(null);
    const [sending, setSending] = useState(false);
    const [clientMessageId, setClientMessageId] = useState(() => newClientMessageId());
    const sendingRef = useRef(false);
    const definitiveRef = useRef(false);
    const loadControllerRef = useRef<AbortController | null>(null);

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
                    const usable = items.filter((channel) => startChannelAction(channel) !== "blocked");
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
        if (!open) {
            loadControllerRef.current?.abort();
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
        setClientMessageId(newClientMessageId());
        loadChannels();
        return () => {
            loadControllerRef.current?.abort();
        };
    }, [open, orgId, contactId, loadChannels]);

    const channelsView = channels.map((channel) => ({
        channel,
        action: startChannelAction(channel),
    }));
    const selectedEntry = channelsView.find((entry) => entry.channel.integration_id === selectedId) ?? null;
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
        regenerateIdForChange();
    }

    function changeChannel(integrationId: string) {
        if (sendingRef.current) return;
        setSelectedId(integrationId);
        setErrorMessage(null);
        setBlockedChannelId(null);
        setFallbackConversation(null);
        regenerateIdForChange();
    }

    function openConversation(conversationId: string, personal: boolean) {
        onClose();
        navigate(contactConversationPath(orgId, conversationId, personal));
    }

    function applyFailure(failure: unknown, channel: ContactChannel) {
        if (!(failure instanceof ApiError)) {
            setErrorMessage(t("contacts.errGeneric"));
            return;
        }
        const details =
            typeof failure.details === "object" && failure.details !== null
                ? (failure.details as Record<string, unknown>)
                : {};
        if (isDefinitiveFailure(failure)) definitiveRef.current = true;
        if (failure.status === 404) {
            setErrorMessage(t("contacts.errNotFound"));
            setBlockedChannelId(channel.integration_id);
            return;
        }
        if (failure.status === 403) {
            setErrorMessage(t("contacts.errForbidden"));
            setBlockedChannelId(channel.integration_id);
            return;
        }
        switch (failure.code) {
            case "conversation_exists": {
                setErrorMessage(t("contacts.errConversationExists"));
                const conversationId = details["conversation_id"];
                if (typeof conversationId === "string" && conversationId.trim() !== "") {
                    setFallbackConversation({
                        integrationId: channel.integration_id,
                        conversationId: conversationId.trim(),
                    });
                } else {
                    setBlockedChannelId(channel.integration_id);
                }
                return;
            }
            case "channel_disconnected":
                setErrorMessage(t("contacts.errChannelDisconnected"));
                setBlockedChannelId(channel.integration_id);
                return;
            case "not_on_channel":
                setErrorMessage(t("contacts.errNotOnChannel"));
                setBlockedChannelId(channel.integration_id);
                return;
            case "not_compatible":
                setErrorMessage(t("contacts.errNotCompatible"));
                setBlockedChannelId(channel.integration_id);
                return;
            case "idempotency_conflict":
                setErrorMessage(t("contacts.errIdempotencyConflict"));
                return;
            case "channel_check_failed":
                setErrorMessage(t("contacts.errChannelCheckFailed"));
                return;
            default:
                setErrorMessage(failure.status === 0 ? t("contacts.offline") : t("contacts.errGeneric"));
        }
    }

    async function submit() {
        if (sendingRef.current || selected === null) return;
        if (effectiveAction !== "send" || text.trim() === "") return;
        sendingRef.current = true;
        setSending(true);
        setErrorMessage(null);
        try {
            const started = await startContactConversation(orgId, contactId, {
                integration_id: selected.integration_id,
                text: text.trim(),
                client_message_id: clientMessageId,
            });
            definitiveRef.current = false;
            onStarted?.(started.conversation_id);
            openConversation(started.conversation_id, selected.personal);
        } catch (failure) {
            applyFailure(failure, selected);
        } finally {
            sendingRef.current = false;
            setSending(false);
        }
    }

    const loadingChannels = channelsStatus === "loading";
    const channelsNotFound =
        channelsStatus === "error" && channelsError instanceof ApiError && channelsError.status === 404;

    return (
        <SofaModal
            open={open}
            onOpenChange={(next) => {
                if (!next && !sendingRef.current) onClose();
            }}
            title={t("contacts.newConversation")}
            description={hasText(contactName) ? contactName : undefined}
            closeLabel={t("contacts.closeDialog")}
            size="sm"
            id="poph-contact-start-conversation"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={sending} onClick={onClose}>
                        {t("common.cancel")}
                    </SofaButton>
                    {channelsStatus === "ready" && effectiveAction === "open" && openConversationId !== null && selected !== null && (
                        <SofaButton
                            variant="primary"
                            icon={<IconMessage size={14} aria-hidden="true" />}
                            onClick={() => openConversation(openConversationId, selected.personal)}
                        >
                            {t("contacts.openConversation")}
                        </SofaButton>
                    )}
                    {channelsStatus === "ready" && effectiveAction === "send" && (
                        <SofaButton
                            variant="primary"
                            loading={sending}
                            disabled={sending || text.trim() === ""}
                            onClick={() => void submit()}
                        >
                            {sending ? t("contacts.sending") : t("contacts.send")}
                        </SofaButton>
                    )}
                </>
            }
        >
            <div className="poph-contact-start">
                {loadingChannels && (
                    <div className="poph-contact-start__loading" role="status" aria-live="polite" aria-busy="true">
                        <SofaSkeleton width="46%" height={13} />
                        <SofaSkeleton lines={2} height={14} />
                        <span className="poph-contact-states__visually-hidden">{t("contacts.loadingChannels")}</span>
                    </div>
                )}

                {channelsNotFound && <ContactNotFoundState onBack={onClose} />}

                {channelsStatus === "error" && !channelsNotFound && (
                    channelsError instanceof ApiError && channelsError.status === 0
                        ? <ContactOfflineState onRetry={loadChannels} />
                        : <ContactErrorState title={t("contacts.channelsError")} onRetry={loadChannels} />
                )}

                {channelsStatus === "ready" && channels.length === 0 && (
                    <ContactEmptyState
                        icon={<IconMessage size={24} aria-hidden="true" />}
                        title={t("contacts.noChannels")}
                    />
                )}

                {channelsStatus === "ready" && channels.length > 0 && (
                    <>
                        {errorMessage !== null && (
                            <SofaBanner tone="danger" className="poph-contact-start__error">
                                {errorMessage}
                            </SofaBanner>
                        )}
                        <fieldset className="poph-contact-start__channels">
                            <legend className="poph-contact-start__legend">{t("contacts.channelLabel")}</legend>
                            {channelsView.map(({ channel, action }) => {
                                const reason = channelReason(channel, action);
                                return (
                                    <div className="poph-contact-start__channel" key={channel.integration_id}>
                                        <SofaRadio
                                            name="poph-contact-start-channel"
                                            value={channel.integration_id}
                                            label={<ContactChannelLabel channel={channel} />}
                                            description={reason ?? undefined}
                                            checked={selectedId === channel.integration_id}
                                            disabled={
                                                sending ||
                                                action === "blocked" ||
                                                blockedChannelId === channel.integration_id
                                            }
                                            onChange={() => changeChannel(channel.integration_id)}
                                        />
                                    </div>
                                );
                            })}
                        </fieldset>
                        <SofaField label={t("contacts.messageLabel")} htmlFor="poph-contact-start-message">
                            {(control) => (
                                <SofaTextarea
                                    {...withoutDescribedBy(control)}
                                    value={text}
                                    rows={4}
                                    placeholder={t("contacts.messagePlaceholder")}
                                    disabled={sending}
                                    onChange={(event) => updateText(event.target.value)}
                                />
                            )}
                        </SofaField>
                    </>
                )}
            </div>
        </SofaModal>
    );
}
