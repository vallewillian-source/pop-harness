import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { View } from "react-native";
import { useLocalSearchParams, usePathname, useRouter } from "expo-router";
import { isGroupPeer, normalizeAvatarVersion } from "@console/api/avatars";
import type { ConversationMessage } from "@console/api/conversation";
import {
    ORG_EVENT_AGENT_AVATAR,
    ORG_EVENT_ASSIGNMENT_CHANGED,
    ORG_EVENT_CONVERSATION_AVATAR,
    ORG_EVENT_CONVERSATION_UPDATED,
    ORG_EVENT_MESSAGE_REACTIONS,
    ORG_EVENT_READ_UPDATED,
    ORG_EVENT_TURN_FINISHED,
    ORG_EVENT_TURN_STARTED,
    parseAgentAvatarEvent,
    parseAvatarEvent,
    type OrgEvent,
} from "@console/api/events";
import {
    patchConversationAgentAvatar,
    patchConversationAvatar,
    type InboxConversation,
} from "@console/api/inbox";
import {
    conversationAbilities,
    conversationOwner,
    isAiActive,
    turnIsStreaming,
    type ConversationAbilities,
} from "@console/components/inbox/conversationData";
import {
    useConversationDetail,
    useConversationMessages,
    useRunningTurn,
} from "@console/components/inbox/useConversation";
import { useReadMarker } from "@console/components/inbox/useReadMarker";
import { ConversationComposerSlot } from "../../../../../src/features/conversation/composer";
import {
    ConversationHeader,
    channelLabelKey,
    conversationDisplayName,
} from "../../../../../src/features/conversation/header";
import { ConversationTimeline } from "../../../../../src/features/conversation/timeline";
import { useI18n } from "../../../../../src/i18n";
import { IconArrowLeft } from "../../../../../src/icons";
import { useSession } from "../../../../../src/session";
import { useOrgEventsContext } from "../../../../../src/shell";
import { spacing, useTheme } from "../../../../../src/theme";
import { AppText, Button, EmptyState, IconButton, Skeleton, Surface } from "../../../../../src/ui";

export type ComposerSlotProps = {
    orgId: string;
    conversationId: string;
    conversation: InboxConversation;
    actorName: string;
    abilities: ConversationAbilities;
    onConversationChange: (conversation: InboxConversation) => void;
    onMessageSent: (message: ConversationMessage) => void;
    onRefresh: () => void;
};

export function ComposerSlot(props: ComposerSlotProps): ReactNode {
    return <ConversationComposerSlot {...props} />;
}

function turnIdOf(event: OrgEvent): string | null {
    const rawPayload = event.data["payload"];
    const payload =
        rawPayload !== null && typeof rawPayload === "object" && !Array.isArray(rawPayload)
            ? (rawPayload as Record<string, unknown>)
            : event.data;
    const turnId = payload["turn_id"];
    return typeof turnId === "string" && turnId !== "" ? turnId : null;
}

function paramValue(value: string | string[] | undefined): string {
    if (Array.isArray(value)) return value[0] ?? "";
    return value ?? "";
}

export default function ConversationScreen() {
    const params = useLocalSearchParams<{
        orgId?: string | string[];
        conversationId?: string | string[];
    }>();
    const orgId = paramValue(params.orgId);
    const conversationId = paramValue(params.conversationId);
    const router = useRouter();
    const pathname = usePathname();
    const insideInternalLine = pathname.includes("/internal/line/");
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const { session, canWrite } = useSession();
    const actorId = session?.user?.id ?? null;
    const actorName = session?.user?.display_name ?? "";

    const detail = useConversationDetail(orgId, conversationId);
    const conversation = detail.conversation;
    useEffect(() => {
        if (insideInternalLine || conversation === null) return;
        const owner = conversation.channel_owner_actor_id?.trim() ?? "";
        if (owner === "") return;
        router.replace(
            `/orgs/${encodeURIComponent(orgId)}/internal/line/${encodeURIComponent(conversation.id)}`,
        );
    }, [conversation, insideInternalLine, orgId, router]);
    const messageState = useConversationMessages(orgId, conversationId);
    const {
        events,
        status: streamStatus,
        lastEventId,
        openGeneration,
        reconnect,
    } = useOrgEventsContext();

    const abilities = conversationAbilities(
        session?.role ?? null,
        canWrite,
        conversation?.agent_id,
    );
    const owner = conversationOwner(
        conversation?.status ?? "open",
        conversation?.assignee_id ?? null,
    );
    const clientName = conversation === null ? "" : conversationDisplayName(conversation);
    const agentName =
        conversation === null
            ? ""
            : conversation.agent_id === null
              ? translate("inbox.noAssistant")
              : (conversation.agent_name?.trim() || conversation.agent?.name?.trim() || "");
    const channel = conversation?.channel ?? null;
    const channelLabel =
        conversation === null
            ? ""
            : (() => {
                  const key = channelLabelKey(conversation.channel);
                  return key === null ? conversation.channel : translate(key);
              })();

    const [openMarker, setOpenMarker] = useState<string | null>(null);
    const [openUnread, setOpenUnread] = useState(0);
    const openCaptured = useRef<string | null>(null);
    useEffect(() => {
        if (conversation === null) return;
        if (openCaptured.current === conversation.id) return;
        openCaptured.current = conversation.id;
        setOpenMarker(conversation.last_read_message_id ?? null);
        setOpenUnread(Math.max(0, conversation.unread ?? 0));
    }, [conversation]);

    const newestMessageId =
        messageState.messages.length === 0
            ? null
            : (messageState.messages[messageState.messages.length - 1]?.id ?? null);
    useReadMarker({
        orgId,
        conversationId,
        targetId: newestMessageId,
        ready: messageState.loaded && !messageState.loading && messageState.error === null,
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

    const [eventTurn, setEventTurn] = useState<{
        active: boolean;
        turnId: string | null;
    }>({ active: false, turnId: null });
    const wasStreaming = useRef(false);
    const processedEventId = useRef<number>(lastEventId ?? 0);
    const initializedEvents = useRef(false);
    if (!initializedEvents.current) {
        initializedEvents.current = true;
        processedEventId.current = lastEventId ?? 0;
    }
    useEffect(() => {
        setEventTurn({ active: false, turnId: null });
    }, [conversationId]);

    const liveConversation = useRef<InboxConversation | null>(conversation);
    liveConversation.current = conversation;

    const detailReloadTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
    const reloadDetail = detail.reload;
    const scheduleDetailReload = useCallback(() => {
        if (detailReloadTimer.current !== undefined) {
            clearTimeout(detailReloadTimer.current);
        }
        detailReloadTimer.current = setTimeout(() => {
            detailReloadTimer.current = undefined;
            reloadDetail();
        }, 200);
    }, [reloadDetail]);
    useEffect(
        () => () => {
            if (detailReloadTimer.current !== undefined) {
                clearTimeout(detailReloadTimer.current);
            }
        },
        [],
    );

    const applyConversation = detail.apply;
    const refreshMessages = messageState.refresh;
    const refreshReactions = messageState.refreshReactions;
    useEffect(() => {
        const fresh = events.filter((event) => event.id > processedEventId.current);
        if (fresh.length === 0) return;
        processedEventId.current =
            fresh[fresh.length - 1]?.id ?? processedEventId.current;
        for (const event of fresh) {
            if (event.kind === ORG_EVENT_AGENT_AVATAR) {
                const ref = parseAgentAvatarEvent(event);
                if (ref !== null) {
                    const current = liveConversation.current;
                    if (current !== null && ref.agentId === current.agent_id) {
                        const patched = patchConversationAgentAvatar(
                            current,
                            ref.avatarVersion,
                            ref.avatarBorderColor,
                        );
                        if (patched !== current) {
                            liveConversation.current = patched;
                            applyConversation(patched);
                        }
                    }
                }
                continue;
            }
            if (event.conversationId !== conversationId) continue;
            if (event.kind === ORG_EVENT_READ_UPDATED) continue;
            if (event.kind === ORG_EVENT_TURN_STARTED) {
                setEventTurn({ active: true, turnId: turnIdOf(event) });
                continue;
            }
            if (event.kind === ORG_EVENT_TURN_FINISHED) {
                setEventTurn({ active: false, turnId: null });
                continue;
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
                            applyConversation(patched);
                        }
                    }
                }
                continue;
            }
            if (event.kind === ORG_EVENT_MESSAGE_REACTIONS) {
                refreshReactions();
                continue;
            }
            if (
                event.kind === ORG_EVENT_CONVERSATION_UPDATED ||
                event.kind === ORG_EVENT_ASSIGNMENT_CHANGED
            ) {
                scheduleDetailReload();
            }
            refreshMessages();
        }
    }, [
        events,
        conversationId,
        applyConversation,
        refreshMessages,
        refreshReactions,
        scheduleDetailReload,
    ]);

    const handledOpen = useRef(openGeneration);
    useEffect(() => {
        if (openGeneration === handledOpen.current) return;
        handledOpen.current = openGeneration;
        if (openGeneration <= 1) return;
        reloadDetail();
        refreshMessages();
    }, [openGeneration, reloadDetail, refreshMessages]);

    const streamOpen = streamStatus === "open";
    const aiActive =
        conversation !== null &&
        conversation.agent_id !== null &&
        isAiActive(conversation.status, conversation.assignee_id ?? null);
    const turn = useRunningTurn(orgId, conversationId, aiActive && !streamOpen);
    const streamingActive = streamOpen
        ? eventTurn.active &&
          (eventTurn.turnId === null ||
              !messageState.messages.some((message) => message.turn_id === eventTurn.turnId))
        : turn !== null && turnIsStreaming(turn, messageState.messages);
    useEffect(() => {
        if (streamingActive) {
            wasStreaming.current = true;
            return;
        }
        if (wasStreaming.current) {
            wasStreaming.current = false;
            refreshMessages();
        }
    }, [streamingActive, refreshMessages]);
    const streaming = streamingActive
        ? {
              agentName:
                  agentName === "" ? translate("inbox.ownerAiTag") : agentName,
              tools: turn?.tools ?? [],
          }
        : null;

    const groupConversation =
        conversation !== null && isGroupPeer(conversation.external_peer);
    const avatarVersions = useMemo(
        () => ({
            contact: groupConversation
                ? null
                : normalizeAvatarVersion(conversation?.avatar_version),
            account: groupConversation
                ? null
                : normalizeAvatarVersion(conversation?.account_avatar_version),
        }),
        [
            groupConversation,
            conversation?.avatar_version,
            conversation?.account_avatar_version,
        ],
    );

    const goBack = useCallback(() => {
        if (router.canGoBack()) {
            router.back();
            return;
        }
        router.replace(
            insideInternalLine
                ? `/orgs/${encodeURIComponent(orgId)}/internal`
                : `/orgs/${encodeURIComponent(orgId)}/inbox`,
        );
    }, [router, orgId, insideInternalLine]);

    const openDetails = useCallback(() => {
        router.push(
            insideInternalLine
                ? `/orgs/${encodeURIComponent(orgId)}/internal/line/${encodeURIComponent(conversationId)}/details`
                : `/orgs/${encodeURIComponent(orgId)}/inbox/${encodeURIComponent(conversationId)}/details`,
        );
    }, [router, orgId, conversationId, insideInternalLine]);

    if (detail.loading && conversation === null) {
        return (
            <View
                testID="conversation-screen-loading"
                style={{ flex: 1, backgroundColor: tokens.popBg }}
            >
                <View
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        gap: spacing.md,
                        paddingHorizontal: spacing.lg,
                        paddingVertical: spacing.md,
                        borderBottomWidth: 1,
                        borderBottomColor: tokens.popLine,
                    }}
                >
                    <Skeleton width={44} height={44} radius="avatarSm" />
                    <Skeleton width={36} height={36} radius="avatar" />
                    <View style={{ flex: 1, gap: spacing.xs }}>
                        <Skeleton width={160} height={16} />
                        <Skeleton width={110} height={12} />
                    </View>
                </View>
                <View
                    accessible
                    accessibilityLabel={translate("conversation.loadingHistory")}
                    accessibilityState={{ busy: true }}
                    style={{ flex: 1, padding: spacing.xl, gap: spacing.lg }}
                >
                    {[0, 1, 2].map((row) => (
                        <View
                            key={row}
                            style={{ alignItems: row % 2 === 0 ? "flex-start" : "flex-end" }}
                        >
                            <Skeleton
                                width="72%"
                                height={row % 2 === 0 ? 56 : 42}
                                radius="card"
                            />
                        </View>
                    ))}
                </View>
            </View>
        );
    }

    if (conversation === null) {
        const status = (detail.error as { status?: unknown } | null)?.status;
        const denied = status === 403 || status === 404;
        return (
            <View
                testID="conversation-screen-error"
                style={{ flex: 1, backgroundColor: tokens.popBg }}
            >
                <View
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        paddingHorizontal: spacing.lg,
                        paddingVertical: spacing.md,
                    }}
                >
                    <IconButton
                        testID="conversation-error-back"
                        label={translate("conversation.backToInbox")}
                        variant="ghost"
                        onPress={goBack}
                    >
                        <IconArrowLeft size={18} />
                    </IconButton>
                </View>
                <EmptyState
                    tone="error"
                    title={translate(denied ? "inbox.deniedTitle" : "inbox.errorTitle")}
                    description={translate(
                        denied ? "inbox.deniedDescription" : "inbox.errorDescription",
                    )}
                    action={
                        denied ? (
                            <Button
                                testID="conversation-error-action"
                                variant="secondary"
                                size="sm"
                                onPress={goBack}
                            >
                                {translate("inbox.deniedAction")}
                            </Button>
                        ) : (
                            <Button
                                testID="conversation-error-retry"
                                variant="secondary"
                                size="sm"
                                onPress={detail.reload}
                            >
                                {translate("inbox.retry")}
                            </Button>
                        )
                    }
                    secondaryActions={
                        denied ? null : (
                            <Button
                                testID="conversation-error-home"
                                variant="subtle"
                                size="sm"
                                onPress={goBack}
                            >
                                {translate("inbox.backHome")}
                            </Button>
                        )
                    }
                />
            </View>
        );
    }

    return (
        <View
            testID="conversation-screen"
            style={{ flex: 1, backgroundColor: tokens.popBg }}
        >
            <ConversationHeader
                orgId={orgId}
                conversation={conversation}
                channelLabel={channelLabel}
                owner={owner}
                onBack={goBack}
                onOpenDetails={openDetails}
            />
            {streamStatus === "retrying" || streamStatus === "failed" ? (
                <Surface
                    tone="warn"
                    rounded="none"
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        gap: spacing.md,
                        paddingHorizontal: spacing.xl,
                        paddingVertical: spacing.md,
                    }}
                >
                    <AppText
                        testID="conversation-feed-banner"
                        variant="bodySm"
                        tone="warning"
                        style={{ flex: 1 }}
                    >
                        {translate("inbox.feedReconnecting")}
                    </AppText>
                    <Button
                        testID="conversation-feed-reconnect"
                        variant="subtle"
                        size="sm"
                        onPress={reconnect}
                    >
                        {translate("inbox.feedReconnectNow")}
                    </Button>
                </Surface>
            ) : null}
            <ConversationTimeline
                orgId={orgId}
                conversationId={conversationId}
                messages={messageState.messages}
                loading={messageState.loading}
                error={messageState.error}
                onRetry={messageState.reload}
                hasMore={messageState.nextCursor !== null}
                loadingMore={messageState.loadingMore}
                onLoadMore={messageState.loadMore}
                unread={openUnread}
                unreadMarker={openMarker}
                viewerId={actorId}
                channel={conversation.channel}
                avatarVersions={avatarVersions}
                agentAvatar={{
                    agentId: conversation.agent_id,
                    avatarVersion: conversation.agent_avatar_version ?? null,
                    borderColor: conversation.agent_avatar_border_color ?? null,
                }}
                streaming={streaming}
                names={{ client: clientName, agent: agentName, actor: actorName }}
            />
            <ComposerSlot
                orgId={orgId}
                conversationId={conversationId}
                conversation={conversation}
                actorName={actorName}
                abilities={abilities}
                onConversationChange={detail.apply}
                onMessageSent={messageState.append}
                onRefresh={messageState.refresh}
            />
        </View>
    );
}
