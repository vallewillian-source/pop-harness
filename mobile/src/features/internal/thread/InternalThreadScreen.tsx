import { useContext, useEffect, useMemo, useRef, useState } from "react";
import { ScrollView, View, type ScrollViewInstance } from "react-native";
import { SafeAreaInsetsContext, type EdgeInsets } from "react-native-safe-area-context";
import { ApiError } from "@console/api/client";
import { ConversationFileError } from "@console/api/conversationFiles";
import type { InternalMessage } from "@console/api/internalChat";
import {
    actorLabel,
    participantSummaryIds,
    type InternalNames,
    type InternalSystemEvent,
} from "@console/components/internal/internalData";
import { useI18n } from "../../../i18n";
import {
    IconCheck,
    IconInfo,
    IconMessage,
    IconRefresh,
} from "../../../icons";
import { MessageText } from "../../../markdown/MessageText";
import { controlBackground, radii, spacing, usePlane, useTheme } from "../../../theme";
import {
    AppText,
    Avatar,
    Button,
    EmptyState,
    IconButton,
    Skeleton,
    Tag,
} from "../../../ui";
import { ConversationTopBar } from "../../thread/ConversationTopBar";
import type { AttachmentUploadHandler } from "../../messaging/AttachmentTray";
import { uploadInternalAttachment } from "../../messaging/attachmentUpload";
import { InternalComposer } from "../composer/InternalComposer";
import {
    useInternalInbox,
    type InternalOutgoingMessage,
} from "../InternalInboxProvider";
import { InternalParticipantsSheet } from "../participants/InternalParticipantsSheet";
import { internalDate, internalTime } from "../list/stamp";

const ZERO_INSETS: EdgeInsets = { top: 0, left: 0, right: 0, bottom: 0 };

type Entry =
    | { key: string; at: number; kind: "message"; message: InternalMessage }
    | { key: string; at: number; kind: "system"; system: InternalSystemEvent }
    | { key: string; at: number; kind: "outgoing"; outgoing: InternalOutgoingMessage };

function entriesOf(
    messages: readonly InternalMessage[],
    systemEvents: readonly InternalSystemEvent[],
    outgoing: readonly InternalOutgoingMessage[],
): Entry[] {
    const entries: Entry[] = messages.map((message) => ({
        key: `message:${message.id}`,
        at: message.created_at,
        kind: "message",
        message,
    }));
    for (const system of systemEvents) {
        entries.push({ key: `system:${system.key}`, at: system.at, kind: "system", system });
    }
    for (const item of outgoing) {
        entries.push({ key: `outgoing:${item.key}`, at: item.createdAt, kind: "outgoing", outgoing: item });
    }
    return entries.sort((left, right) => {
        if (left.at !== right.at) return left.at - right.at;
        return left.key < right.key ? -1 : left.key > right.key ? 1 : 0;
    });
}

function dividerMessageId(
    messages: readonly InternalMessage[],
    unread: number,
    selfId: string | null,
): string | undefined {
    if (unread <= 0) return undefined;
    let seen = 0;
    for (let index = messages.length - 1; index >= 0; index -= 1) {
        const message = messages[index];
        if (message === undefined) continue;
        if (selfId !== null && message.author_id === selfId) continue;
        seen += 1;
        if (seen >= unread) return message.id;
    }
    return undefined;
}

function systemText(
    system: InternalSystemEvent,
    names: InternalNames,
    translate: ReturnType<typeof useI18n>["translate"],
): string {
    const actor = actorLabel(system.actorId, names);
    const member = actorLabel(system.memberId, names);
    if (system.kind === "added") {
        return translate("internal.systemAddedParticipant", { actor, member });
    }
    if (system.kind === "removed") {
        return translate("internal.systemRemovedParticipant", { actor, member });
    }
    return translate("internal.systemLeftGroup", { member });
}

function MessageBubble({
    message,
    own,
    names,
    locale,
}: {
    message: InternalMessage;
    own: boolean;
    names: InternalNames;
    locale: string;
}) {
    const { translate } = useI18n();
    const { tokens, mode } = useTheme();
    const plane = usePlane();
    const author =
        message.author_name?.trim() ||
        (message.author_id === null ? "?" : actorLabel(message.author_id, names));
    return (
        <View style={{ alignItems: own ? "flex-end" : "flex-start" }}>
            <View
                testID={`internal-message-${message.id}`}
                style={{
                    maxWidth: "86%",
                    paddingVertical: spacing.md,
                    paddingHorizontal: spacing.lg,
                    borderRadius: radii.button,
                    backgroundColor: own
                        ? tokens.popSuccessSoft
                        : controlBackground(plane, mode, "rest"),
                    gap: spacing.xs,
                }}
            >
                <View
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        gap: spacing.sm,
                    }}
                >
                    <AppText
                        variant="labelCaps"
                        tone={own ? "success" : "secondary"}
                        numberOfLines={1}
                        style={{ flexShrink: 1 }}
                    >
                        {author}
                    </AppText>
                    {own ? <Tag tier="quiet">{translate("internal.youTag")}</Tag> : null}
                    <AppText
                        variant="monoBody"
                        tone="muted"
                        style={{ fontSize: 10, lineHeight: 12, marginLeft: "auto" }}
                    >
                        {internalTime(message.created_at, locale)}
                    </AppText>
                </View>
                <MessageText text={message.text} />
            </View>
        </View>
    );
}

function OutgoingBubble({
    item,
    locale,
    retry,
}: {
    item: InternalOutgoingMessage;
    locale: string;
    retry: (key: string) => void;
}) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const failed = item.status === "failed";
    const author = item.authorName.trim() === "" ? "?" : item.authorName;
    return (
        <View
            testID={`internal-outgoing-${item.key}`}
            style={{
                alignItems: "flex-end",
                opacity: item.status === "sending" ? 0.72 : 1,
            }}
        >
            <View
                style={{
                    maxWidth: "86%",
                    paddingVertical: spacing.md,
                    paddingHorizontal: spacing.lg,
                    borderRadius: radii.button,
                    backgroundColor: failed ? tokens.popDangerSoft : tokens.popSuccessSoft,
                    gap: spacing.xs,
                }}
            >
                <View
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        gap: spacing.sm,
                    }}
                >
                    <AppText
                        variant="labelCaps"
                        tone={failed ? "danger" : "success"}
                        numberOfLines={1}
                        style={{ flexShrink: 1 }}
                    >
                        {author}
                    </AppText>
                    <Tag tier="quiet">{translate("internal.youTag")}</Tag>
                    <AppText
                        variant="monoBody"
                        tone="muted"
                        style={{ fontSize: 10, lineHeight: 12, marginLeft: "auto" }}
                    >
                        {internalTime(item.createdAt, locale)}
                    </AppText>
                </View>
                <MessageText text={item.text} />
                {item.status === "sending" ? (
                    <AppText variant="bodySm" tone="muted">
                        {translate("internal.sending")}
                    </AppText>
                ) : (
                    <View
                        style={{
                            flexDirection: "row",
                            justifyContent: "flex-end",
                            alignItems: "center",
                        }}
                    >
                        <Button
                            testID={`internal-outgoing-retry-${item.key}`}
                            variant="secondary"
                            size="sm"
                            icon={<IconRefresh size={14} />}
                            onPress={() => retry(item.key)}
                        >
                            {translate("internal.retry")}
                        </Button>
                    </View>
                )}
            </View>
        </View>
    );
}

function ThreadSkeleton() {
    const { translate } = useI18n();
    return (
        <View
            testID="internal-thread-skeleton"
            accessibilityLabel={translate("internal.loadingConversation")}
            style={{ gap: spacing.lg, paddingTop: spacing.md }}
        >
            <Skeleton width="62%" height={48} radius="button" />
            <Skeleton width="52%" height={40} radius="button" style={{ alignSelf: "flex-end" }} />
            <Skeleton width="70%" height={56} radius="button" />
            <Skeleton width="46%" height={44} radius="button" style={{ alignSelf: "flex-end" }} />
        </View>
    );
}

export function InternalThreadScreen() {
    const { translate, locale } = useI18n();
    const { tokens } = useTheme();
    const inbox = useInternalInbox();
    const insets = useContext(SafeAreaInsetsContext) ?? ZERO_INSETS;
    const [draft, setDraft] = useState("");
    const [uploaded, setUploaded] = useState<InternalMessage[]>([]);
    const scroller = useRef<ScrollViewInstance | null>(null);
    const nearBottom = useRef(true);
    const selected = inbox.selected;
    const selectedId = inbox.selectedId;
    const [markedReadId, setMarkedReadId] = useState<string | null>(null);

    useEffect(() => {
        setDraft("");
        setUploaded([]);
    }, [selectedId]);

    useEffect(() => {
        setMarkedReadId(null);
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
        setDraft("");
        void inbox.send(clean);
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
            onProgress: request.onProgress,
            signal: request.signal,
        });
        setUploaded((previous) =>
            previous.some((item) => item.id === message.id) ? previous : [...previous, message],
        );
        return message;
    };

    let previousDay = "";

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
            <ScrollView
                ref={scroller}
                style={{ flex: 1 }}
                contentContainerStyle={{ gap: spacing.md, paddingBottom: spacing.xl }}
                showsVerticalScrollIndicator={false}
                keyboardShouldPersistTaps="handled"
                onScroll={(event) => {
                    const { contentOffset, contentSize, layoutMeasurement } = event.nativeEvent;
                    nearBottom.current =
                        contentSize.height - contentOffset.y - layoutMeasurement.height < 120;
                }}
                scrollEventThrottle={16}
                onContentSizeChange={() => {
                    if (nearBottom.current) scroller.current?.scrollToEnd({ animated: false });
                }}
            >
                {entries.map((entry) => {
                    const day = new Date(entry.at).toDateString();
                    const divider = day !== previousDay;
                    previousDay = day;
                    return (
                        <View key={entry.key} style={{ gap: spacing.md }}>
                            {divider ? (
                                <AppText variant="labelCaps" tone="muted" align="center">
                                    {internalDate(entry.at, locale)}
                                </AppText>
                            ) : null}
                            {entry.kind === "system" ? (
                                <View
                                    testID={`internal-system-${entry.system.key}`}
                                    style={{ alignItems: "center", gap: 2 }}
                                >
                                    <AppText variant="bodySm" tone="muted" align="center">
                                        {systemText(entry.system, inbox.names, translate)}
                                    </AppText>
                                    <AppText
                                        variant="monoBody"
                                        tone="muted"
                                        style={{ fontSize: 10, lineHeight: 12 }}
                                    >
                                        {internalTime(entry.system.at, locale)}
                                    </AppText>
                                </View>
                            ) : entry.kind === "outgoing" ? (
                                <OutgoingBubble
                                    item={entry.outgoing}
                                    locale={locale}
                                    retry={inbox.retryOutgoing}
                                />
                            ) : (
                                <>
                                    {entry.message.id === dividerId ? (
                                        <View
                                            testID="internal-unread-divider"
                                            style={{
                                                flexDirection: "row",
                                                alignItems: "center",
                                                gap: spacing.md,
                                            }}
                                        >
                                            <View
                                                style={{
                                                    flex: 1,
                                                    height: 1,
                                                    backgroundColor: tokens.popLine,
                                                }}
                                            />
                                            <AppText variant="labelCaps" tone="muted">
                                                {translate("internal.unreadDivider", {
                                                    count: unreadForOpen,
                                                })}
                                            </AppText>
                                            <View
                                                style={{
                                                    flex: 1,
                                                    height: 1,
                                                    backgroundColor: tokens.popLine,
                                                }}
                                            />
                                        </View>
                                    ) : null}
                                    <MessageBubble
                                        message={entry.message}
                                        own={
                                            inbox.selfId !== null &&
                                            entry.message.author_id === inbox.selfId
                                        }
                                        names={inbox.names}
                                        locale={locale}
                                    />
                                </>
                            )}
                        </View>
                    );
                })}
            </ScrollView>
        );

    return (
        <View testID="internal-thread-screen" style={rootStyle}>
            {header}
            <View style={{ flex: 1, paddingHorizontal: spacing.xl }}>{timeline}</View>
            <InternalComposer
                value={draft}
                onChange={setDraft}
                onSend={submitDraft}
                sending={inbox.sending}
                readOnly={!inbox.canWrite}
                placeholder={translate("internal.composerPlaceholder", { name: title })}
                error={inbox.sendError}
                orgId={inbox.orgId}
                conversationId={selected.id}
                onUploadFile={uploadFile}
            />
            <InternalParticipantsSheet />
        </View>
    );
}
