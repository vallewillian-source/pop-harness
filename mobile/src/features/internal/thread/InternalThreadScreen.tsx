import { useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import { FlatList, View } from "react-native";
import * as Clipboard from "expo-clipboard";
import { SafeAreaInsetsContext, type EdgeInsets } from "react-native-safe-area-context";
import { ApiError } from "@console/api/client";
import { ConversationFileError } from "@console/api/conversationFiles";
import type { InternalMessage } from "@console/api/internalChat";
import { actorLabel, participantSummaryIds } from "@console/components/internal/internalData";
import { targetFromMessage } from "@console/replies/replyTarget";
import type { MessageReply, ReplyTarget } from "@console/replies/types";
import { useI18n } from "../../../i18n";
import { IconCheck, IconInfo, IconMessage } from "../../../icons";
import { spacing, useTheme } from "../../../theme";
import { AppText, Avatar, Button, EmptyState, IconButton, Toast } from "../../../ui";
import { useMessageJump } from "../../conversation/reply/useMessageJump";
import { MessageSheet } from "../../conversation/reply/MessageSheet";
import { ConversationTopBar } from "../../thread/ConversationTopBar";
import type { AttachmentUploadHandler } from "../../messaging/AttachmentTray";
import { uploadInternalAttachment } from "../../messaging/attachmentUpload";
import { InternalComposer } from "../composer/InternalComposer";
import { useInternalDraft } from "../composer/useInternalDraft";
import { useInternalInbox } from "../InternalInboxProvider";
import { InternalParticipantsSheet } from "../participants/InternalParticipantsSheet";
import { InternalMessageBubble, InternalOutgoingBubble } from "./InternalMessageBubble";
import {
    buildRenderRows,
    DayRow,
    dividerMessageId,
    entriesOf,
    noticeTextKey,
    SystemRow,
    ThreadSkeleton,
    UnreadRow,
    type RenderRow,
} from "./InternalThreadRows";

const ZERO_INSETS: EdgeInsets = { top: 0, left: 0, right: 0, bottom: 0 };

export function InternalThreadScreen() {
    const { translate, locale } = useI18n();
    const { tokens } = useTheme();
    const inbox = useInternalInbox();
    const insets = useContext(SafeAreaInsetsContext) ?? ZERO_INSETS;
    const selected = inbox.selected;
    const selectedId = inbox.selectedId;
    const draftState = useInternalDraft(selectedId);
    const [uploaded, setUploaded] = useState<InternalMessage[]>([]);
    const [markedReadId, setMarkedReadId] = useState<string | null>(null);
    const [sheetMessage, setSheetMessage] = useState<InternalMessage | null>(null);

    useEffect(() => {
        setUploaded([]);
        setMarkedReadId(null);
        setSheetMessage(null);
    }, [selectedId]);

    useEffect(() => {
        if (inbox.readError !== null) setMarkedReadId(null);
    }, [inbox.readError]);

    const selectedConversation = selected;
    const messages = inbox.messages;
    const systemEvents =
        selectedConversation === null ? [] : (inbox.systemEvents[selectedConversation.id] ?? []);
    const outgoing = inbox.outgoing;
    const entries = useMemo(() => {
        const seen = new Set(messages.map((message) => message.id));
        const extra = uploaded.filter(
            (message) => message.conversation_id === selectedId && !seen.has(message.id),
        );
        return entriesOf(extra.length === 0 ? messages : [...messages, ...extra], systemEvents, outgoing);
    }, [messages, uploaded, selectedId, systemEvents, outgoing]);
    const unreadForOpen =
        selectedConversation === null ? 0 : (inbox.unreadOnOpen[selectedConversation.id] ?? 0);
    const liveUnread =
        selectedConversation === null ? 0 : (inbox.unread[selectedConversation.id] ?? 0);
    const dividerLock = useRef<string | null>(null);
    const [dividerId, setDividerId] = useState<string | undefined>(undefined);
    useEffect(() => {
        if (selected === null) {
            dividerLock.current = null;
            setDividerId(undefined);
            return;
        }
        if (dividerLock.current === selected.id) return;
        if (unreadForOpen <= 0 || inbox.messagesLoading || messages.length === 0) return;
        dividerLock.current = selected.id;
        setDividerId(dividerMessageId(messages, unreadForOpen, inbox.selfId));
    }, [
        selected,
        unreadForOpen,
        inbox.messagesLoading,
        inbox.messages,
        inbox.selfId,
        messages,
    ]);

    const rows = useMemo<RenderRow[]>(
        () => buildRenderRows(entries, dividerId, unreadForOpen),
        [dividerId, entries, unreadForOpen],
    );

    const listRef = useRef<FlatList<RenderRow>>(null);
    const atNewest = useRef(true);
    const previousCount = useRef(entries.length);
    const previousConversation = useRef(selectedId);
    const indexOfMessage = useCallback(
        (messageId: string) =>
            rows.findIndex((row) => row.kind === "message" && row.message.id === messageId),
        [rows],
    );
    const onJumpStart = useCallback(() => {
        atNewest.current = false;
    }, []);
    const jump = useMessageJump({ listRef, indexOfMessage, onJumpStart });
    const cancelJump = jump.cancelJump;
    useEffect(() => {
        if (previousConversation.current !== selectedId) {
            previousConversation.current = selectedId;
            previousCount.current = entries.length;
            atNewest.current = true;
            cancelJump();
            return;
        }
        const previous = previousCount.current;
        previousCount.current = entries.length;
        if (entries.length <= previous || previous === 0) return;
        if (!atNewest.current) return;
        listRef.current?.scrollToOffset({ offset: 0, animated: false });
    }, [entries.length, selectedId, cancelJump]);

    const replyTargetFor = useCallback(
        (message: InternalMessage): ReplyTarget => {
            const fallback =
                message.author_name?.trim() ||
                (message.author_id === null ? "" : actorLabel(message.author_id, inbox.names));
            return targetFromMessage(message, { fallbackAuthorName: fallback });
        },
        [inbox.names],
    );

    const rootStyle = {
        flex: 1,
        backgroundColor: tokens.popBg,
        paddingBottom: insets.bottom,
    };

    const backBar = (
        <ConversationTopBar
            testID="internal-thread-header"
            backLabel={translate("internal.backToList")}
            backTestID="internal-thread-back"
            onBack={inbox.backToList}
        />
    );

    if (selected === null) {
        if (selectedId === null) return null;
        if (inbox.listLoading) {
            return (
                <View testID="internal-thread-loading" style={rootStyle}>
                    {backBar}
                    <View style={{ flex: 1, paddingHorizontal: spacing.xl }}>
                        <ThreadSkeleton />
                    </View>
                </View>
            );
        }
        if (inbox.listError === null) {
            return (
                <View testID="internal-thread-unavailable" style={rootStyle}>
                    {backBar}
                    <View
                        style={{
                            flex: 1,
                            justifyContent: "center",
                            paddingHorizontal: spacing.xl,
                        }}
                    >
                        <EmptyState
                            icon={<IconMessage size={22} color={tokens.popTextMuted} />}
                            title={translate("internal.notFoundTitle")}
                            description={translate("internal.notFoundDescription")}
                            action={
                                <Button
                                    testID="internal-not-found-back"
                                    variant="secondary"
                                    size="sm"
                                    onPress={inbox.backToList}
                                >
                                    {translate("internal.notFoundAction")}
                                </Button>
                            }
                        />
                    </View>
                </View>
            );
        }
        if (inbox.listError instanceof ApiError && inbox.listError.status === 403) {
            return (
                <View testID="internal-thread-denied" style={rootStyle}>
                    {backBar}
                    <View
                        style={{
                            flex: 1,
                            justifyContent: "center",
                            paddingHorizontal: spacing.xl,
                        }}
                    >
                        <EmptyState
                            icon={<IconMessage size={22} color={tokens.popTextMuted} />}
                            title={translate("inbox.deniedTitle")}
                            description={translate("inbox.deniedDescription")}
                            action={
                                <Button
                                    testID="internal-denied-action"
                                    variant="secondary"
                                    size="sm"
                                    onPress={inbox.openInbox}
                                >
                                    {translate("inbox.deniedAction")}
                                </Button>
                            }
                        />
                    </View>
                </View>
            );
        }
        return (
            <View testID="internal-thread-error" style={rootStyle}>
                {backBar}
                <View
                    style={{
                        flex: 1,
                        justifyContent: "center",
                        paddingHorizontal: spacing.xl,
                    }}
                >
                    <EmptyState
                        tone="error"
                        title={translate("internal.errorTitle")}
                        description={translate("internal.errorDescription")}
                        action={
                            <Button
                                testID="internal-thread-retry"
                                variant="secondary"
                                size="sm"
                                onPress={inbox.reloadList}
                            >
                                {translate("internal.retry")}
                            </Button>
                        }
                    />
                </View>
            </View>
        );
    }

    const title = inbox.conversationTitleOf(selected);
    const summaryIds = participantSummaryIds(selected, inbox.selfId);
    const summaryNames = summaryIds.map((actorId) => actorLabel(actorId, inbox.names)).join(", ");
    const summaryMore = selected.participants.length > summaryIds.length ? "…" : "";
    const count =
        selected.participants.length === 1
            ? translate("internal.participantsCountOne", { count: selected.participants.length })
            : translate("internal.participantsCountMany", { count: selected.participants.length });
    const hasUnread = unreadForOpen > 0 || liveUnread > 0;
    const showMarkRead =
        hasUnread &&
        messages.length > 0 &&
        markedReadId !== selected.id &&
        !inbox.messagesLoading &&
        !inbox.messagesFailed;

    const handleMarkRead = () => {
        if (selected === null) return;
        setMarkedReadId(selected.id);
        inbox.markRead();
    };

    const header = (
        <ConversationTopBar
            testID="internal-thread-header"
            backLabel={translate("internal.backToList")}
            backTestID="internal-thread-back"
            onBack={inbox.backToList}
            leading={<Avatar name={title} size={36} />}
            title={title}
            titleTestID="internal-thread-title"
            secondary={
                inbox.readError !== null ? (
                    <View role="alert" accessibilityLiveRegion="polite">
                        <AppText
                            testID="internal-thread-read-error"
                            variant="bodySm"
                            tone="danger"
                            numberOfLines={1}
                            style={{ lineHeight: 16 }}
                        >
                            {inbox.readError}
                        </AppText>
                    </View>
                ) : (
                    <AppText
                        testID="internal-thread-summary"
                        variant="bodySm"
                        tone="muted"
                        numberOfLines={1}
                        style={{ lineHeight: 16 }}
                    >
                        {`${summaryNames}${summaryMore} · ${count}`}
                    </AppText>
                )
            }
            trailing={
                <>
                    <IconButton
                        testID="internal-thread-participants"
                        label={translate("internal.participantsButton")}
                        variant="ghost"
                        onPress={() => inbox.setDrawerOpen(true)}
                    >
                        <IconInfo size={18} />
                    </IconButton>
                    {showMarkRead ? (
                        <IconButton
                            testID="internal-thread-mark-read"
                            label={translate("internal.markAsRead")}
                            variant="ghost"
                            loading={inbox.markingRead}
                            disabled={
                                inbox.messagesLoading ||
                                inbox.messages.length === 0 ||
                                inbox.markingRead
                            }
                            onPress={handleMarkRead}
                        >
                            <IconCheck size={18} />
                        </IconButton>
                    ) : null}
                </>
            }
        />
    );

    const submitDraft = (text: string) => {
        const clean = text.trim();
        if (clean === "" || inbox.sending || !inbox.canWrite) return;
        const reply = draftState.reply;
        draftState.clear();
        void inbox.send(clean, reply);
    };

    const uploadFile: AttachmentUploadHandler = async (request) => {
        if (selected === null) {
            throw new ConversationFileError(0, "invalid", "file upload is unavailable");
        }
        const message = await uploadInternalAttachment({
            orgId: inbox.orgId,
            conversationId: selected.id,
            file: request.file,
            clientMessageId: request.clientMessageId,
            caption: request.caption,
            replyToMessageId: request.replyToMessageId ?? null,
            onProgress: request.onProgress,
            signal: request.signal,
        });
        setUploaded((previous) =>
            previous.some((item) => item.id === message.id) ? previous : [...previous, message],
        );
        return message;
    };

    const canComposeReply = inbox.canWrite;
    const timeline =
        inbox.messagesLoading && messages.length === 0 ? (
            <ThreadSkeleton />
        ) : inbox.messagesFailed && messages.length === 0 ? (
            <EmptyState
                testID="internal-thread-error"
                tone="error"
                title={translate("internal.errorTitle")}
                description={translate("internal.errorDescription")}
                action={
                    <Button
                        testID="internal-thread-retry"
                        variant="secondary"
                        size="sm"
                        onPress={inbox.reloadMessages}
                    >
                        {translate("internal.retry")}
                    </Button>
                }
            />
        ) : entries.length === 0 ? (
            <AppText
                testID="internal-thread-empty"
                variant="bodyMd"
                tone="muted"
                align="center"
                style={{ paddingVertical: spacing.xxxl }}
            >
                {translate("internal.noMessages")}
            </AppText>
        ) : (
            <View style={{ flex: 1 }}>
                <FlatList<RenderRow>
                    ref={listRef}
                    testID="internal-thread-timeline"
                    data={rows}
                    inverted
                    keyExtractor={(item) => item.key}
                    removeClippedSubviews={false}
                    keyboardShouldPersistTaps="handled"
                    showsVerticalScrollIndicator={false}
                    style={{ flex: 1 }}
                    scrollEventThrottle={16}
                    onScroll={(event) => {
                        const offset = event.nativeEvent?.contentOffset?.y;
                        if (typeof offset === "number") atNewest.current = offset <= 12;
                    }}
                    onScrollBeginDrag={jump.handleScrollBeginDrag}
                    onScrollToIndexFailed={jump.handleScrollToIndexFailed}
                    contentContainerStyle={{ paddingBottom: spacing.xl, gap: spacing.md }}
                    renderItem={({ item }) => {
                        if (item.kind === "day") {
                            return <DayRow at={item.at} locale={locale} />;
                        }
                        if (item.kind === "unread") {
                            return <UnreadRow count={item.count} />;
                        }
                        if (item.kind === "system") {
                            return (
                                <View testID={`internal-system-${item.system.key}`}>
                                    <SystemRow
                                        system={item.system}
                                        names={inbox.names}
                                        locale={locale}
                                    />
                                </View>
                            );
                        }
                        if (item.kind === "outgoing") {
                            return (
                                <InternalOutgoingBubble
                                    item={item.outgoing}
                                    locale={locale}
                                    retry={inbox.retryOutgoing}
                                    selfId={inbox.selfId}
                                />
                            );
                        }
                        return (
                            <InternalMessageBubble
                                message={item.message}
                                own={
                                    inbox.selfId !== null &&
                                    item.message.author_id === inbox.selfId
                                }
                                names={inbox.names}
                                locale={locale}
                                orgId={inbox.orgId}
                                conversationId={selected.id}
                                selfId={inbox.selfId}
                                onReply={
                                    canComposeReply
                                        ? (message) => draftState.setReply(replyTargetFor(message))
                                        : undefined
                                }
                                onOpenSheet={setSheetMessage}
                                onQuotePress={(reply: MessageReply) => jump.jumpToReply(reply)}
                                highlighted={jump.highlightedMessageId === item.message.id}
                                highlightOpacity={jump.highlightOpacity}
                            />
                        );
                    }}
                />
                {jump.notice === null ? null : (
                    <View
                        pointerEvents="box-none"
                        style={{
                            position: "absolute",
                            left: spacing.xl,
                            right: spacing.xl,
                            bottom: spacing.lg,
                            alignItems: "center",
                        }}
                    >
                        <Toast
                            testID="internal-reply-notice"
                            tone="warn"
                            title={translate(noticeTextKey(jump.notice.state))}
                            duration={4800}
                            onDismiss={jump.dismissNotice}
                            dismissLabel={translate("bot.trayDismiss")}
                        />
                    </View>
                )}
            </View>
        );

    return (
        <View testID="internal-thread-screen" style={rootStyle}>
            {header}
            <View style={{ flex: 1, paddingHorizontal: spacing.xl }}>{timeline}</View>
            <InternalComposer
                value={draftState.text}
                onChange={draftState.setText}
                onSend={submitDraft}
                sending={inbox.sending}
                readOnly={!inbox.canWrite}
                placeholder={translate("internal.composerPlaceholder")}
                error={inbox.sendError}
                orgId={inbox.orgId}
                conversationId={selected.id}
                onUploadFile={uploadFile}
                replyTarget={draftState.reply}
                replyFocusRequest={draftState.replyFocusRequest}
                onCancelReply={draftState.clearReply}
                onReplyConsumed={draftState.consumeReply}
                currentMemberId={inbox.selfId}
            />
            <MessageSheet
                visible={sheetMessage !== null}
                canReply={canComposeReply && sheetMessage?.can_reply === true}
                canCopy={(sheetMessage?.text?.trim() ?? "") !== ""}
                onReply={() => {
                    if (sheetMessage === null) return;
                    draftState.setReply(replyTargetFor(sheetMessage));
                }}
                onCopy={() => {
                    if (sheetMessage === null) return;
                    const text = sheetMessage.text ?? "";
                    void Clipboard.setStringAsync(text).catch(() => undefined);
                }}
                onClose={() => setSheetMessage(null)}
            />
            <InternalParticipantsSheet />
        </View>
    );
}
