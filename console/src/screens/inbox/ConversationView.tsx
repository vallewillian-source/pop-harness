import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useMatch, useLocation, useNavigate, useParams } from "react-router-dom";
import { SofaConfirmDialog } from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import {
    assignConversation,
    closeConversation,
    handbackConversation,
    loadMessages,
    reopenConversation,
    sendHumanMessage,
    takeoverConversation,
    transferConversation,
    isReplyTargetNotFoundError,
    type ConversationAttachment,
    type ConversationMessage,
    type ReplySendOutcome,
} from "../../api/conversation";
import {
    ORG_EVENT_AGENT_AVATAR,
    ORG_EVENT_ASSIGNMENT_CHANGED,
    ORG_EVENT_CONVERSATION_AVATAR,
    ORG_EVENT_CONVERSATION_UPDATED,
    ORG_EVENT_READ_UPDATED,
    ORG_EVENT_TURN_FINISHED,
    ORG_EVENT_TURN_STARTED,
    parseAgentAvatarEvent,
    parseAvatarEvent,
    parseMessageUpdatedEvent,
    parseReactionEvent,
    type OrgEvent,
} from "../../api/events";
import { invalidateAgentAvatar } from "../../api/agentAvatars";
import { uploadConversationFile } from "../../api/conversationFiles";
import { isGroupPeer, normalizeAvatarVersion } from "../../api/avatars";
import {
    markConversationRead,
    patchConversationAgentAvatar,
    patchConversationAvatar,
    type InboxConversation,
} from "../../api/inbox";
import { useOrgEvents } from "../../hooks/useOrgEvents";
import { useI18n } from "../../i18n";
import { audioSession } from "../../media/audioSession";
import { useSession } from "../../session/Session";
import { ConversationAssignDialog } from "../../components/inbox/ConversationAssignDialog";
import type { AttachmentUploadHandler } from "../../components/inbox/AttachmentQueue";
import { ConversationComposer } from "../../components/inbox/ConversationComposer";
import { ConversationControlStrip } from "../../components/inbox/ConversationControlStrip";
import { ConversationHeader } from "../../components/inbox/ConversationHeader";
import { ConversationTimeline } from "../../components/inbox/ConversationTimeline";
import { InboxRightPanel } from "../../components/inbox/InboxRightPanel";
import { useReadMarker } from "../../components/inbox/useReadMarker";
import { useDraftReply } from "../../components/inbox/useDrafts";
import { useReactions } from "../../components/inbox/reactions/useReactions";
import {
    ConversationSkeleton,
    InboxDenied,
    InboxError,
    InboxFeedBanner,
} from "../../components/inbox/InboxStates";
import {
    channelKey,
    conversationName,
    memberLineOwnerId,
    useInboxDepartments,
    useInboxWhatsappNumbers,
    useMemberLineOwner,
    viaNumberFor,
} from "../../components/inbox/inboxData";
import {
    canReopenBySending,
    composerFocusRequested,
    conversationAbilities,
    conversationActionErrorKey,
    conversationOwner,
    isAiActive,
    isDevicePaused,
    isVersionConflict,
    messageSide,
    newClientMessageId,
    parseAttachments,
    turnIsStreaming,
} from "../../components/inbox/conversationData";
import { targetFromMessage } from "../../replies/replyTarget";
import type { ReplyFields, ReplySummaryContext, ReplyTarget } from "../../replies/types";
import {
    useConversationDetail,
    useConversationMessages,
    useRunningTurn,
} from "../../components/inbox/useConversation";
import {
    InboxPanelSlot,
    InboxPanelToggle,
    useInboxPanelOptional,
} from "./InboxWorkspace";
import "../../styles/audio-attachment.css";
import "../../styles/inbox.css";
import "../../styles/inbox-conversation.css";
import "../../styles/inbox-reactions.css";
import "../../styles/inbox-reply.css";

type Dialog = "assign" | "close" | "handback" | null;

function turnIdOf(event: OrgEvent): string | null {
    const rawPayload = event.data["payload"];
    const payload =
        rawPayload !== null && typeof rawPayload === "object" && !Array.isArray(rawPayload)
            ? (rawPayload as Record<string, unknown>)
            : event.data;
    const turnId = payload["turn_id"];
    return typeof turnId === "string" && turnId !== "" ? turnId : null;
}

export function ConversationView() {
    const { orgId = "", conversationId = "" } = useParams();
    const navigate = useNavigate();
    const location = useLocation();
    const focusComposer = composerFocusRequested(location.state);
    const { translate: t } = useI18n();
    const { session, canWrite } = useSession();
    const inboxPanel = useInboxPanelOptional();

    const actorId = session?.user?.id ?? null;
    const actorName = session?.user?.display_name ?? "";
    const { setReply } = useDraftReply(conversationId);

    const detail = useConversationDetail(orgId, conversationId);
    const conversation = detail.conversation;
    const lineRoute = useMatch("/orgs/:orgId/inbox/internal/line/:conversationId") !== null;
    const backPath = lineRoute
        ? `/orgs/${encodeURIComponent(orgId)}/inbox/internal`
        : `/orgs/${encodeURIComponent(orgId)}/inbox`;
    useEffect(() => {
        if (conversation === null || lineRoute) return;
        const owner = conversation.channel_owner_actor_id?.trim() ?? "";
        if (owner === "") return;
        navigate(
            `/orgs/${encodeURIComponent(orgId)}/inbox/internal/line/${encodeURIComponent(
                conversation.id,
            )}`,
            { replace: true, state: location.state },
        );
    }, [conversation, lineRoute, location.state, navigate, orgId]);
    const abilities = conversationAbilities(
        session?.role ?? null,
        canWrite,
        conversation?.agent_id,
    );
    const liveConversation = useRef<InboxConversation | null>(conversation);
    liveConversation.current = conversation;
    const versionRef = useRef<number | undefined>(conversation?.version);
    versionRef.current = conversation?.version;
    const departments = useInboxDepartments(orgId);
    const whatsappNumbers = useInboxWhatsappNumbers(orgId);
    const memberOwner = useMemberLineOwner(conversation);
    const memberLabel =
        memberOwner === null ? null : t("inbox.memberWhatsapp", { name: memberOwner.name });

    const messages = useConversationMessages(orgId, conversationId);
    const refresh = useCallback(() => messages.refresh(), [messages.refresh]);
    const appendMessage = messages.append;
    const refreshReactions = messages.refreshReactions;
    const activeConversation = useRef(conversationId);
    activeConversation.current = conversationId;
    const pendingUpdated = useRef<Set<string>>(new Set());
    const refreshUpdatedMessage = useCallback(
        async (messageId: string) => {
            if (pendingUpdated.current.has(messageId)) return;
            pendingUpdated.current.add(messageId);
            const targetOrg = orgId;
            const targetConversation = conversationId;
            try {
                let cursor: string | null = null;
                for (let page = 0; page < 200; page += 1) {
                    const loaded = await loadMessages(targetOrg, targetConversation, cursor);
                    if (activeConversation.current !== targetConversation) return;
                    const found = loaded.items.find((item) => item.id === messageId);
                    if (found !== undefined) {
                        appendMessage(found);
                        return;
                    }
                    if (loaded.next_cursor === null) return;
                    cursor = loaded.next_cursor;
                }
            } catch {
                return;
            } finally {
                pendingUpdated.current.delete(messageId);
            }
        },
        [appendMessage, conversationId, orgId],
    );
    useEffect(() => {
        return () => {
            audioSession.stopAll();
        };
    }, [conversationId]);
    const syncedStatus = useRef<{ conversationId: string; status: string } | null>(null);
    const conversationStatus = conversation?.status ?? null;
    const conversationKey = conversation?.id ?? conversationId;

    useEffect(() => {
        if (conversationStatus === null) return;
        const current = syncedStatus.current;
        if (current === null || current.conversationId !== conversationKey) {
            syncedStatus.current = {
                conversationId: conversationKey,
                status: conversationStatus,
            };
            return;
        }
        if (current.status === conversationStatus) return;
        syncedStatus.current = {
            conversationId: conversationKey,
            status: conversationStatus,
        };
        refreshReactions();
    }, [conversationKey, conversationStatus, refreshReactions]);

    const reactions = useReactions({
        orgId,
        conversationId,
        messages: messages.messages,
        ready: messages.loaded && !messages.loading && messages.error === null,
        actorId,
        actorName,
        patchReactions: messages.patchReactions,
        patchOwnReactions: messages.patchOwnReactions,
    });

    const [openMarker, setOpenMarker] = useState<string | null>(null);
    const [openUnread, setOpenUnread] = useState(0);
    const openCaptured = useRef<string | null>(null);
    const [dialog, setDialog] = useState<Dialog>(null);
    const [busy, setBusy] = useState<string | null>(null);
    const [actionError, setActionError] = useState<string | null>(null);
    const [sending, setSending] = useState(false);
    const [sendError, setSendError] = useState<string | null>(null);
    const [reopenedAnnouncement, setReopenedAnnouncement] = useState(false);
    const [lastOutboxState, setLastOutboxState] = useState<string | null>(null);
    const [sendConflict, setSendConflict] = useState(false);
    const pendingClientId = useRef<{ id: string; text: string } | null>(null);

    const attachments = useMemo<ConversationAttachment[]>(() => {
        const seen = new Set<string>();
        const list: ConversationAttachment[] = [];
        for (const message of messages.messages) {
            for (const attachment of parseAttachments(message.attachments)) {
                if (seen.has(attachment.id)) continue;
                seen.add(attachment.id);
                list.push(attachment);
            }
        }
        return list;
    }, [messages.messages]);

    const agentName =
        conversation === null
            ? ""
            : conversation.agent_id === null
              ? (memberLabel ?? t("inbox.noAssistant"))
              : (conversation.agent_name?.trim() ?? "");
    const clientName = conversation === null ? "" : conversationName(conversation);
    const departmentId = conversation?.target_department_id ?? null;
    const departmentName =
        departmentId === null
            ? ""
            : (departments.find((item) => item.id === departmentId)?.name ?? "");
    const groupConversation =
        conversation !== null && isGroupPeer(conversation.external_peer);
    const replyContext = useMemo<ReplySummaryContext>(
        () => ({
            currentMemberId: actorId,
            isOwnerPersonalLine: conversation !== null && memberLineOwnerId(conversation) !== null,
        }),
        [actorId, conversation],
    );
    useEffect(() => {
        const onKeyDown = (event: globalThis.KeyboardEvent) => {
            if (!event.altKey || event.ctrlKey || event.metaKey) return;
            const key = typeof event.key === "string" ? event.key.toLowerCase() : "";
            if (event.code !== "KeyR" && key !== "r") return;
            if (event.defaultPrevented) return;
            const list = messages.messages as Array<ConversationMessage & ReplyFields>;
            const active = document.activeElement as HTMLElement | null;
            const focusedRow =
                active !== null && typeof active.closest === "function"
                    ? active.closest("[data-message-id]")
                    : null;
            const focusedId = focusedRow?.getAttribute("data-message-id") ?? null;
            let chosen: (ConversationMessage & ReplyFields) | null = null;
            if (focusedId !== null) {
                const focused = list.find((message) => message.id === focusedId) ?? null;
                if (
                    focused === null ||
                    focused.can_reply !== true ||
                    messageSide(focused) === "system"
                ) {
                    return;
                }
                chosen = focused;
            } else {
                for (let index = list.length - 1; index >= 0; index -= 1) {
                    const candidate = list[index];
                    if (candidate === undefined) continue;
                    if (candidate.direction !== "in") continue;
                    if (messageSide(candidate) === "system") continue;
                    if (candidate.can_reply !== true) continue;
                    chosen = candidate;
                    break;
                }
            }
            if (chosen === null) return;
            event.preventDefault();
            const side = messageSide(chosen);
            const fallback =
                side === "in" ? clientName : side === "agent" ? agentName : actorName;
            setReply(targetFromMessage(chosen, { fallbackAuthorName: fallback }));
        };
        window.addEventListener("keydown", onKeyDown);
        return () => window.removeEventListener("keydown", onKeyDown);
    }, [actorName, agentName, clientName, messages.messages, setReply]);
    const channel = conversation === null ? null : channelKey(conversation.channel);
    const channelLabel =
        conversation === null
            ? ""
            : channel === null
              ? conversation.channel
              : t(channel);
    const viaNumber =
        conversation === null ? undefined : viaNumberFor(conversation, whatsappNumbers);
    const owner = conversationOwner(
        conversation?.status ?? "open",
        conversation?.assignee_id ?? null,
    );
    const devicePaused = isDevicePaused(conversation);
    const aiActive =
        conversation !== null &&
        conversation.agent_id !== null &&
        isAiActive(conversation.status, conversation.assignee_id ?? null);
    const reopenOnSend = canReopenBySending(
        conversation?.status ?? null,
        conversation?.channel ?? null,
        abilities,
    );
    const [eventTurn, setEventTurn] = useState<{
        active: boolean;
        turnId: string | null;
    }>({ active: false, turnId: null });
    const wasStreaming = useRef(false);

    useEffect(() => {
        setReopenedAnnouncement(false);
        setEventTurn({ active: false, turnId: null });
    }, [conversationId]);

    useEffect(() => {
        if (conversation === null) return;
        if (openCaptured.current === conversation.id) return;
        openCaptured.current = conversation.id;
        setOpenMarker(conversation.last_read_message_id ?? null);
        setOpenUnread(Math.max(0, conversation.unread ?? 0));
    }, [conversation]);

    const newestMessageId =
        messages.messages.length === 0
            ? null
            : (messages.messages[messages.messages.length - 1]?.id ?? null);
    useReadMarker({
        orgId,
        conversationId,
        targetId: newestMessageId,
        ready: messages.loaded && !messages.loading && messages.error === null,
        enabled: conversation !== null,
        onMarked: () => {
            if (conversation !== null && newestMessageId !== null) {
                detail.apply({
                    ...conversation,
                    unread: 0,
                    last_read_message_id: newestMessageId,
                });
            }
        },
    });

    const detailReloadTimer = useRef<number | undefined>(undefined);
    useEffect(
        () => () => {
            if (detailReloadTimer.current !== undefined) {
                globalThis.clearTimeout(detailReloadTimer.current);
            }
        },
        [],
    );
    const reloadDetail = detail.reload;
    const scheduleDetailReload = useCallback(() => {
        if (detailReloadTimer.current !== undefined) {
            globalThis.clearTimeout(detailReloadTimer.current);
        }
        detailReloadTimer.current = globalThis.setTimeout(() => {
            detailReloadTimer.current = undefined;
            reloadDetail();
        }, 200);
    }, [reloadDetail]);

    const feed = useOrgEvents(orgId, {
        actorId: actorId,
        loadUnread: false,
        onEvent: (event) => {
            if (event.kind === ORG_EVENT_AGENT_AVATAR) {
                const ref = parseAgentAvatarEvent(event);
                if (ref !== null) {
                    invalidateAgentAvatar(orgId, ref.agentId);
                    const current = liveConversation.current;
                    if (current !== null && ref.agentId === current.agent_id) {
                        const patched = patchConversationAgentAvatar(
                            current,
                            ref.avatarVersion,
                            ref.avatarBorderColor,
                        );
                        if (patched !== current) {
                            liveConversation.current = patched;
                            detail.apply(patched);
                        }
                    }
                }
                return;
            }
            if (event.conversationId !== conversationId) return;
            if (event.kind === ORG_EVENT_READ_UPDATED) return;
            if (event.kind === ORG_EVENT_TURN_STARTED) {
                setEventTurn({ active: true, turnId: turnIdOf(event) });
                return;
            }
            if (event.kind === ORG_EVENT_TURN_FINISHED) {
                setEventTurn({ active: false, turnId: null });
                return;
            }
            if (event.kind === ORG_EVENT_CONVERSATION_AVATAR) {
                const avatar = parseAvatarEvent(event);
                if (avatar !== null) {
                    const current = liveConversation.current;
                    if (current !== null) {
                        const patched = patchConversationAvatar(
                            current,
                            avatar.kind,
                            avatar.version,
                        );
                        if (patched !== current) {
                            liveConversation.current = patched;
                            detail.apply(patched);
                        }
                    }
                }
                return;
            }
            if (
                event.kind === ORG_EVENT_CONVERSATION_UPDATED ||
                event.kind === ORG_EVENT_ASSIGNMENT_CHANGED
            ) {
                scheduleDetailReload();
            }
            const updated = parseMessageUpdatedEvent(event);
            if (updated !== null) {
                void refreshUpdatedMessage(updated.messageId);
                return;
            }
            const reactionRef = parseReactionEvent(event);
            if (reactionRef !== null) {
                reactions.noteEvent(reactionRef);
                return;
            }
            messages.refresh();
        },
    });
    const openGeneration = feed.openGeneration;
    useEffect(() => {
        if (!openGeneration || openGeneration <= 1) return;
        reloadDetail();
        refresh();
    }, [openGeneration, reloadDetail, refresh]);

    const streamOpen = feed.status === "open";
    const turn = useRunningTurn(
        orgId,
        conversationId,
        aiActive && !streamOpen,
    );
    const streamingActive = streamOpen
        ? eventTurn.active &&
          (eventTurn.turnId === null ||
              !messages.messages.some((message) => message.turn_id === eventTurn.turnId))
        : turn !== null && turnIsStreaming(turn, messages.messages);

    useEffect(() => {
        if (streamingActive) {
            wasStreaming.current = true;
            return;
        }
        if (wasStreaming.current) {
            wasStreaming.current = false;
            messages.refresh();
        }
    }, [streamingActive, messages.refresh]);

    const markRead = useCallback(async () => {
        if (conversation === null) return;
        setBusy("read");
        setActionError(null);
        try {
            await markConversationRead(orgId, conversation.id, newestMessageId);
            detail.apply({
                ...conversation,
                unread: 0,
                last_read_message_id: newestMessageId,
            });
        } catch {
            setActionError(t("conversation.actionFailed"));
        } finally {
            setBusy(null);
        }
    }, [conversation, detail, newestMessageId, orgId, t]);

    const runAction = useCallback(
        async (
            name: string,
            action: () => Promise<InboxConversation>,
            closeDialog: boolean,
        ): Promise<boolean> => {
            setBusy(name);
            setActionError(null);
            try {
                const next = await action();
                detail.apply(next);
                refresh();
                if (closeDialog) setDialog(null);
                return true;
            } catch (failure) {
                setActionError(t(conversationActionErrorKey(failure)));
                return false;
            } finally {
                setBusy(null);
            }
        },
        [detail, refresh, t],
    );

    const send = async (
        text: string,
        replyToMessageId?: string,
    ): Promise<ReplySendOutcome> => {
        const previous = pendingClientId.current;
        const clientMessageId =
            previous !== null && previous.text === text ? previous.id : newClientMessageId();
        pendingClientId.current = { id: clientMessageId, text: text };
        setSending(true);
        setSendError(null);
        setReopenedAnnouncement(false);
        setSendConflict(false);
        try {
            const sent = await sendHumanMessage(orgId, conversationId, {
                text: text,
                clientMessageId: clientMessageId,
                ifMatch: versionRef.current,
                ...(replyToMessageId === undefined
                    ? {}
                    : { replyToMessageId }),
            });
            pendingClientId.current = null;
            versionRef.current = sent.conversation.version;
            messages.append(sent.message);
            detail.apply(sent.conversation);
            if (sent.reopened === true) setReopenedAnnouncement(true);
            setLastOutboxState(sent.outbox.state);
            refresh();
            return true;
        } catch (failure) {
            if (isReplyTargetNotFoundError(failure)) return "reply_target_not_found";
            if (isVersionConflict(failure)) {
                setSendConflict(true);
            } else {
                setSendError(t("conversation.sendFailed"));
            }
            return false;
        } finally {
            setSending(false);
        }
    };

    const uploadFile: AttachmentUploadHandler = async (request) => {
        setSendError(null);
        setReopenedAnnouncement(false);
        try {
            const sent = await uploadConversationFile({
                orgId,
                conversationId,
                file: request.file,
                clientMessageId: request.clientMessageId,
                caption: request.caption,
                ifMatch: versionRef.current,
                ...(request.replyToMessageId === undefined
                    ? {}
                    : { replyToMessageId: request.replyToMessageId }),
                onProgress: request.onProgress,
                signal: request.signal,
            });
            versionRef.current = sent.conversation.version;
            messages.append(sent.message);
            detail.apply(sent.conversation);
            if (sent.reopened === true) setReopenedAnnouncement(true);
            setLastOutboxState(sent.outbox.state);
            refresh();
        } catch (failure) {
            if (isVersionConflict(failure)) setSendConflict(true);
            throw failure;
        }
    };

    const reloadAfterConflict = () => {
        setSendConflict(false);
        setSendError(null);
        detail.reload();
        refresh();
    };

    const goBack = () => navigate(backPath);

    const assistantNavigate = (route: string) => {
        const base = `/orgs/${encodeURIComponent(orgId)}`;
        switch (route) {
            case "inbox":
                navigate(`${base}/inbox`);
                return;
            case "agents":
                navigate(`${base}/agents`);
                return;
            case "knowledge":
                navigate(`${base}/knowledge`);
                return;
            case "channels":
                navigate(`${base}/channels`);
                return;
            case "team":
                navigate(`${base}/departamentos`);
                return;
            case "products":
                navigate(`${base}/products`);
                return;
            case "company":
                navigate(`${base}/empresa`);
                return;
            case "help":
                navigate(`${base}/ajuda`);
                return;
            default:
                return;
        }
    };

    if (detail.loading && conversation === null) {
        return (
            <section className="poph-inbox poph-conv">
                <InboxFeedBanner status={feed.status} onReconnect={feed.reconnect} />
                <ConversationSkeleton />
            </section>
        );
    }

    if (conversation === null) {
        return (
            <section className="poph-inbox poph-conv">
                <InboxFeedBanner status={feed.status} onReconnect={feed.reconnect} />
                <div className="poph-inbox-state">
                    {detail.error instanceof ApiError &&
                    (detail.error.status === 403 || detail.error.status === 404) ? (
                        <InboxDenied onBack={goBack} />
                    ) : (
                        <InboxError
                            error={detail.error}
                            onRetry={detail.reload}
                            onBack={() => navigate(`/orgs/${encodeURIComponent(orgId)}/inicio`)}
                        />
                    )}
                </div>
            </section>
        );
    }

    return (
        <div className="poph-conv-layout">
            <section className="poph-inbox poph-conv">
            <InboxFeedBanner status={feed.status} onReconnect={feed.reconnect} />
            <ConversationHeader
                conversation={conversation}
                channelLabel={channelLabel}
                departmentName={departmentName}
                departmentId={departmentId}
                owner={owner}
                abilities={abilities}
                busy={
                    busy === "takeover" ||
                    busy === "handback" ||
                    busy === "reopen" ||
                    busy === "close" ||
                    busy === "assign"
                }
                panelToggle={<InboxPanelToggle className="poph-conv-head__panel" />}
                onHandback={() => setDialog("handback")}
                onAssign={() => setDialog("assign")}
                onClose={() => setDialog("close")}
                onMarkRead={() => void markRead()}
                onReopen={() =>
                    void runAction(
                        "reopen",
                        () => reopenConversation(orgId, conversationId, conversation.version),
                        false,
                    )
                }
                onTogglePanel={inboxPanel === null ? undefined : inboxPanel.togglePanel}
                backTo={backPath}
            />

            <ConversationControlStrip
                owner={owner}
                devicePaused={devicePaused}
                agentName={agentName}
                actorName={actorName}
                departmentName={departmentName}
                orgId={orgId}
                agentId={conversation.agent_id}
                agentAvatarVersion={conversation.agent_avatar_version}
                agentAvatarBorderColor={conversation.agent_avatar_border_color}
                memberLabel={memberLabel}
                personal={conversation.personal === true}
                abilities={abilities}
                busy={busy === "takeover" || busy === "handback" || busy === "reopen"}
                onTakeover={() =>
                    void runAction(
                        "takeover",
                        () => takeoverConversation(orgId, conversationId),
                        false,
                    )
                }
                onHandback={() => setDialog("handback")}
            />

            {actionError !== null && dialog === null && (
                <p className="poph-conv-banner" role="alert">
                    {actionError}
                </p>
            )}

            <ConversationTimeline
                orgId={orgId}
                conversationId={conversationId}
                messages={messages.messages}
                loading={messages.loading}
                error={messages.error}
                onRetry={messages.reload}
                hasMore={messages.nextCursor !== null}
                loadingMore={messages.loadingMore}
                onLoadMore={messages.loadMore}
                unread={openUnread}
                unreadMarker={openMarker}
                viewerId={actorId}
                channel={conversation.channel}
                avatarVersions={{
                    contact: groupConversation
                        ? null
                        : normalizeAvatarVersion(conversation.avatar_version),
                    account: groupConversation
                        ? null
                        : normalizeAvatarVersion(conversation.account_avatar_version),
                }}
                agentAvatar={{
                    agentId: conversation.agent_id,
                    avatarVersion: conversation.agent_avatar_version ?? null,
                    borderColor: conversation.agent_avatar_border_color ?? null,
                }}
                streaming={
                    streamingActive
                        ? {
                              agentName:
                                  agentName === "" ? t("inbox.ownerAiTag") : agentName,
                              tools: turn?.tools ?? [],
                          }
                        : null
                }
                names={{ client: clientName, agent: agentName, actor: actorName }}
                isOwnerPersonalLine={conversation !== null && memberLineOwnerId(conversation) !== null}
                onReply={(target: ReplyTarget) => setReply(target)}
                reactions={{
                    onChoose: reactions.choose,
                    onRetry: reactions.retry,
                    errorFor: (messageId) => reactions.errors[messageId] ?? null,
                    pendingFor: (messageId) => reactions.pendingIds.has(messageId),
                }}
            />

            <p className="poph-visually-hidden" role="status" aria-live="polite">
                {reactions.announcement}
            </p>

            <p className="poph-visually-hidden" role="status" aria-live="polite">
                {reopenedAnnouncement ? t("conversation.reopenedAnnouncement") : ""}
            </p>

            <ConversationComposer
                canReply={abilities.canReply}
                closed={conversation.status === "closed"}
                reopenOnSend={reopenOnSend}
                autoFocus={focusComposer}
                aiActive={aiActive}
                actorName={actorName}
                sending={sending}
                error={sendError}
                conflict={sendConflict}
                onReload={reloadAfterConflict}
                onSend={send}
                onUploadFile={uploadFile}
                replyContext={replyContext}
                draftKey={conversationId}
                channel={conversation.channel}
            />

            <SofaConfirmDialog
                open={dialog === "close"}
                onOpenChange={(open) => setDialog(open ? "close" : null)}
                title={t("conversation.closeConfirmTitle")}
                description={t("conversation.closeConfirmBody")}
                confirmLabel={t("conversation.close")}
                cancelLabel={t("conversation.cancelAction")}
                closeLabel={t("conversation.closeDialog")}
                tone="danger"
                loading={busy === "close"}
                onConfirm={() =>
                    void runAction(
                        "close",
                        () =>
                            closeConversation(orgId, conversationId, conversation.version),
                        true,
                    )
                }
            >
                {actionError !== null && (
                    <p className="poph-conv-dialog__error" role="alert">
                        {actionError}
                    </p>
                )}
            </SofaConfirmDialog>

            <SofaConfirmDialog
                open={dialog === "handback"}
                onOpenChange={(open) => setDialog(open ? "handback" : null)}
                title={t("conversation.handbackConfirmTitle")}
                description={t("conversation.handbackConfirmBody")}
                confirmLabel={t("conversation.handback")}
                cancelLabel={t("conversation.cancelAction")}
                closeLabel={t("conversation.closeDialog")}
                loading={busy === "handback"}
                onConfirm={() =>
                    void runAction(
                        "handback",
                        () => handbackConversation(orgId, conversationId),
                        true,
                    )
                }
            >
                {actionError !== null && (
                    <p className="poph-conv-dialog__error" role="alert">
                        {actionError}
                    </p>
                )}
            </SofaConfirmDialog>

            <ConversationAssignDialog
                open={dialog === "assign"}
                onOpenChange={(open) => setDialog(open ? "assign" : null)}
                orgId={orgId}
                conversation={conversation}
                abilities={abilities}
                actorId={actorId}
                busy={busy === "assign"}
                error={actionError}
                onAssign={(target) =>
                    void runAction(
                        "assign",
                        () => assignConversation(orgId, conversationId, target),
                        true,
                    )
                }
            />
            </section>
            <InboxPanelSlot>
                <InboxRightPanel
                    orgId={orgId}
                    conversation={conversation}
                    channelLabel={channelLabel}
                    viaNumber={viaNumber}
                    departments={departments}
                    owner={owner}
                    abilities={abilities}
                    actorId={actorId}
                    attachments={attachments}
                    busy={busy !== null && busy !== "read"}
                    lastEventId={feed.lastEventId}
                    lastOutboxState={lastOutboxState}
                    actorName={actorName}
                    onClose={() => setDialog("close")}
                    onReopen={() =>
                        void runAction(
                            "reopen",
                            () => reopenConversation(orgId, conversationId, conversation.version),
                            false,
                        )
                    }
                    onAssign={(target) =>
                        void runAction(
                            "assign",
                            () => assignConversation(orgId, conversationId, target),
                            false,
                        )
                    }
                    onTransferDepartment={(target) =>
                        void runAction(
                            "transfer",
                            () =>
                                transferConversation(
                                    orgId,
                                    conversationId,
                                    target === "" ? null : target,
                                    t("conversation.transferReason"),
                                ),
                            false,
                        )
                    }
                    onNavigate={assistantNavigate}
                />
            </InboxPanelSlot>
        </div>
    );
}
