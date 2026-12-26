import {
    useEffect,
    useRef,
    useState,
    type MouseEvent as ReactMouseEvent,
    type PointerEvent as ReactPointerEvent,
} from "react";
import { IconInfo, SofaAvatar, SofaButton, SofaIcon, SofaSkeleton } from "@sofacoding/sofa-ui";
import type { AvatarKind, MessageAvatarVersions } from "../../api/avatars";
import { normalizeAvatarVersion } from "../../api/avatars";
import type { ConversationAttachment, ConversationMessage } from "../../api/conversation";
import {
    downloadAttachment,
    formatFileSize,
    isImageAttachment,
    triggerBlobDownload,
} from "../../api/conversationFiles";
import { useAttachmentSource } from "../../hooks/useAttachmentSource";
import { useAvatarSource } from "../../hooks/useAvatarSource";
import { formatTime } from "../../i18n/format";
import { useI18n } from "../../i18n";
import {
    mediaKindLabel,
    translateUnsupportedText,
} from "../../media/mediaText";
import { AgentAvatar } from "../agents/AgentAvatar";
import { EmojiPicker } from "../emoji/EmojiPicker";
import { AttachmentStateCard } from "./AttachmentStateCard";
import { AudioAttachment, isPlayableAudioAttachment } from "./AudioAttachment";
import { closeActiveImagePreview, ImagePreviewDialog } from "./ImagePreviewDialog";
import {
    authorName,
    authorTagKey,
    messageReactions,
    messageSide,
    ownReaction,
    parseAttachments,
    type MessageSide,
} from "./conversationData";
import { targetFromMessage } from "../../replies/replyTarget";
import type {
    MessageReply,
    ReplyFields,
    ReplySummaryContext,
    ReplyTarget,
} from "../../replies/types";
import { MessageActions } from "./message/MessageActions";
import { MessageText } from "./message/MessageText";
import { ReplyQuote } from "./message/ReplyQuote";
import { QuickReactions } from "./reactions/QuickReactions";
import { ReactionPill } from "./reactions/ReactionPill";
import { ReactionSheet } from "./reactions/ReactionSheet";
import { ReactionTrigger } from "./reactions/ReactionTrigger";
import type { ReactionErrorState } from "./reactions/useReactions";

export const LONG_PRESS_MS = 450;
const LONG_PRESS_MOVE_PX = 10;

export type MessageReactionControls = {
    onChoose: (messageId: string, emoji: string) => void;
    onRetry: (messageId: string) => void;
    error: ReactionErrorState | null;
    pending: boolean;
};

const IDENTITY: Record<MessageSide, "clients" | "agents" | "members"> = {
    in: "clients",
    agent: "agents",
    human: "members",
    system: "members",
};

function IconPaperclip({ size = 13 }: { size?: number }) {
    return (
        <SofaIcon size={size} aria-hidden="true">
            <path d="m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48" />
        </SofaIcon>
    );
}

function StickerAttachment({
    attachment,
    orgId,
    conversationId,
}: {
    attachment: ConversationAttachment;
    orgId: string;
    conversationId: string;
}) {
    const { translate: t, locale } = useI18n();
    const validId = attachment.id !== "" && !attachment.id.startsWith("attachment-");
    const source = useAttachmentSource({
        orgId,
        conversationId,
        attachmentId: attachment.id,
        enabled: validId,
    });
    const [previewOpen, setPreviewOpen] = useState(false);
    const previewTriggerRef = useRef<HTMLButtonElement | null>(null);
    const name = attachment.name ?? mediaKindLabel("sticker", locale);
    const failed = !validId || source.status === "error";
    const loading = !failed && source.status !== "ready";

    useEffect(() => {
        setPreviewOpen(false);
    }, [orgId, conversationId, attachment.id]);

    useEffect(() => {
        if (failed || loading || source.url === null) setPreviewOpen(false);
    }, [failed, loading, source.url]);

    return (
        <li className="poph-conv-msg__file poph-conv-msg__file--sticker" ref={source.targetRef}>
            {failed ? (
                <div className="poph-conv-msg__preview poph-conv-msg__preview--error" role="alert">
                    <span className="poph-conv-msg__preview-error-text">
                        {t("conversation.files.fileUnavailable")}
                    </span>
                    <SofaButton
                        variant="subtle"
                        size="sm"
                        onClick={() => {
                            if (validId) source.retry();
                        }}
                    >
                        {t("conversation.files.retry")}
                    </SofaButton>
                </div>
            ) : loading || source.url === null ? (
                <div className="poph-conv-msg__preview poph-conv-msg__preview--loading" aria-busy="true">
                    <SofaSkeleton width="100%" height="100%" radius="8px" />
                    <span className="poph-visually-hidden">{mediaKindLabel("sticker", locale)}</span>
                </div>
            ) : (
                <button
                    ref={previewTriggerRef}
                    type="button"
                    className="poph-conv-msg__sticker"
                    aria-label={t("conversation.files.imagePreviewLabel", { name })}
                    aria-haspopup="dialog"
                    onClick={() => {
                        closeActiveImagePreview();
                        setPreviewOpen(true);
                    }}
                >
                    <img className="poph-conv-msg__sticker-image" src={source.url} alt={name} />
                </button>
            )}
            {previewOpen && source.url !== null && (
                <ImagePreviewDialog
                    open
                    src={source.url}
                    alt={name}
                    name={name}
                    triggerRef={previewTriggerRef}
                    onClose={() => setPreviewOpen(false)}
                />
            )}
        </li>
    );
}

function AttachmentItem({
    attachment,
    orgId,
    conversationId,
}: {
    attachment: ConversationAttachment;
    orgId: string;
    conversationId: string;
}) {
    if (attachment.mediaState === "pending") {
        if (isPlayableAudioAttachment(attachment)) {
            return (
                <AudioAttachment
                    attachment={attachment}
                    orgId={orgId}
                    conversationId={conversationId}
                />
            );
        }
        return (
            <AttachmentStateCard
                kind="pending"
                attachment={attachment}
                orgId={orgId}
                conversationId={conversationId}
            />
        );
    }
    if (attachment.mediaState === "failed") {
        return (
            <AttachmentStateCard
                kind="failed"
                attachment={attachment}
                orgId={orgId}
                conversationId={conversationId}
            />
        );
    }
    if (attachment.dangerous === true) {
        return (
            <AttachmentStateCard
                kind="dangerous"
                attachment={attachment}
                orgId={orgId}
                conversationId={conversationId}
            />
        );
    }
    if (isPlayableAudioAttachment(attachment)) {
        return (
            <AudioAttachment attachment={attachment} orgId={orgId} conversationId={conversationId} />
        );
    }
    if (attachment.kind === "sticker") {
        return (
            <StickerAttachment
                attachment={attachment}
                orgId={orgId}
                conversationId={conversationId}
            />
        );
    }
    return <FileAttachmentItem attachment={attachment} orgId={orgId} conversationId={conversationId} />;
}

function FileAttachmentItem({
    attachment,
    orgId,
    conversationId,
}: {
    attachment: ConversationAttachment;
    orgId: string;
    conversationId: string;
}) {
    const { translate: t } = useI18n();
    const validId = attachment.id !== "" && !attachment.id.startsWith("attachment-");
    const source = useAttachmentSource({
        orgId,
        conversationId,
        attachmentId: attachment.id,
        enabled: validId,
    });
    const [manualError, setManualError] = useState(false);
    const [downloading, setDownloading] = useState(false);
    const [previewOpen, setPreviewOpen] = useState(false);
    const previewTriggerRef = useRef<HTMLButtonElement | null>(null);
    const name = attachment.name ?? t("conversation.attachmentName");
    const size = formatFileSize(attachment.sizeBytes);
    const image = isImageAttachment(attachment);
    const failed = !validId || source.status === "error" || manualError;
    const loading = !failed && source.status !== "ready";

    useEffect(() => {
        setPreviewOpen(false);
    }, [orgId, conversationId, attachment.id]);

    useEffect(() => {
        if (!image || failed || loading || source.url === null) setPreviewOpen(false);
    }, [image, failed, loading, source.url]);

    const retry = () => {
        setManualError(false);
        if (validId) source.retry();
    };

    const download = async () => {
        if (downloading || failed) return;
        setDownloading(true);
        try {
            if (source.status === "ready" && source.url !== null) {
                triggerBlobDownload(source.url, name);
            } else {
                await downloadAttachment(orgId, conversationId, attachment.id, name);
            }
        } catch {
            setManualError(true);
        } finally {
            setDownloading(false);
        }
    };

    const failureTitle = t("conversation.files.downloadFailed", { name });
    const downloadButton = !failed && (
        <SofaButton
            variant="secondary"
            size="sm"
            className="poph-conv-msg__file-download"
            loading={downloading}
            title={downloading ? t("conversation.files.downloading", { name }) : undefined}
            onClick={() => void download()}
        >
            {t("conversation.downloadAttachment")}
        </SofaButton>
    );

    if (image) {
        return (
            <li
                className={`poph-conv-msg__file poph-conv-msg__file--image${
                    failed ? " poph-conv-msg__file--error" : ""
                }`}
                ref={source.targetRef}
            >
                {failed ? (
                    <div
                        className="poph-conv-msg__preview poph-conv-msg__preview--error"
                        role="alert"
                    >
                        <span className="poph-conv-msg__preview-error-text" title={failureTitle}>
                            {t("conversation.files.fileUnavailable")}
                        </span>
                        <SofaButton variant="subtle" size="sm" onClick={retry}>
                            {t("conversation.files.retry")}
                        </SofaButton>
                    </div>
                ) : loading || source.url === null ? (
                    <div
                        className="poph-conv-msg__preview poph-conv-msg__preview--loading"
                        aria-busy="true"
                    >
                        <SofaSkeleton width="100%" height="100%" radius="8px" />
                        <span className="poph-visually-hidden">
                            {t("conversation.files.imageLoading", { name })}
                        </span>
                    </div>
                ) : (
                    <button
                        ref={previewTriggerRef}
                        type="button"
                        className="poph-conv-msg__preview"
                        aria-label={t("conversation.files.imagePreviewLabel", { name })}
                        aria-haspopup="dialog"
                        onClick={() => {
                            closeActiveImagePreview();
                            setPreviewOpen(true);
                        }}
                    >
                        <img className="poph-conv-msg__preview-image" src={source.url} alt={name} />
                    </button>
                )}
                <div className="poph-conv-msg__file-body">
                    <span className="poph-conv-msg__file-icon" aria-hidden="true">
                        <IconPaperclip size={15} />
                    </span>
                    <span className="poph-conv-msg__file-name" title={name}>
                        {name}
                    </span>
                    {size !== "" && <span className="poph-conv-msg__file-size">{size}</span>}
                    {downloadButton}
                </div>
                {previewOpen && source.url !== null && (
                    <ImagePreviewDialog
                        open
                        src={source.url}
                        alt={name}
                        name={name}
                        triggerRef={previewTriggerRef}
                        onClose={() => setPreviewOpen(false)}
                    />
                )}
            </li>
        );
    }

    return (
        <li
            className={`poph-conv-msg__file${failed ? " poph-conv-msg__file--error" : ""}`}
            ref={source.targetRef}
        >
            <div className="poph-conv-msg__file-body">
                <span className="poph-conv-msg__file-icon" aria-hidden="true">
                    <IconPaperclip size={15} />
                </span>
                <span className="poph-conv-msg__file-name" title={name}>
                    {name}
                </span>
                {size !== "" && <span className="poph-conv-msg__file-size">{size}</span>}
                {failed ? (
                    <div className="poph-conv-msg__file-failure" role="alert">
                        <span title={failureTitle}>{t("conversation.files.fileUnavailable")}</span>
                        <SofaButton variant="subtle" size="sm" onClick={retry}>
                            {t("conversation.files.retry")}
                        </SofaButton>
                    </div>
                ) : (
                    downloadButton
                )}
            </div>
        </li>
    );
}

function Attachments({
    attachments,
    orgId,
    conversationId,
}: {
    attachments: ConversationAttachment[];
    orgId: string;
    conversationId: string;
}) {
    if (attachments.length === 0) return null;
    return (
        <ul className="poph-conv-msg__files">
            {attachments.map((attachment, index) => (
                <AttachmentItem
                    key={`${attachment.id}-${index}`}
                    attachment={attachment}
                    orgId={orgId}
                    conversationId={conversationId}
                />
            ))}
        </ul>
    );
}

type MessageHeadPhoto = {
    kind: AvatarKind;
    version: string;
};

function MessageHead({
    side,
    name,
    at,
    orgId,
    conversationId,
    photo,
    agentId,
    agentAvatarVersion,
    agentAvatarBorderColor,
}: {
    side: MessageSide;
    name: string;
    at: number;
    orgId?: string;
    conversationId?: string;
    photo?: MessageHeadPhoto | null;
    agentId?: string | null;
    agentAvatarVersion?: string | null;
    agentAvatarBorderColor?: string | null;
}) {
    const { translate: t } = useI18n();
    const avatarSrc = useAvatarSource({
        orgId: orgId ?? "",
        conversationId: conversationId ?? "",
        kind: photo?.kind ?? "contact",
        version: photo?.version ?? null,
    });
    const plain = side === "in";
    return (
        <div className="poph-conv-msg__head">
            {side === "agent" ? (
                agentId === null ? null : (
                    <AgentAvatar
                        className="poph-conv-msg__avatar"
                        name={name === "" ? "?" : name}
                        size={24}
                        orgId={orgId ?? ""}
                        agentId={agentId ?? ""}
                        avatarVersion={agentAvatarVersion}
                        borderColor={agentAvatarBorderColor}
                    />
                )
            ) : (
                <SofaAvatar
                    key={avatarSrc ?? "initials"}
                    className={
                        plain ? "poph-conv-msg__avatar poph-avatar--plain" : "poph-conv-msg__avatar"
                    }
                    name={name === "" ? "?" : name}
                    src={avatarSrc}
                    size={24}
                    identity={plain ? undefined : IDENTITY[side]}
                />
            )}
            <span className="poph-conv-msg__author">{name === "" ? "—" : name}</span>
            <span className={`poph-conv-msg__tag poph-conv-msg__tag--${side}`}>
                {t(authorTagKey(side))}
            </span>
            <time className="poph-conv-msg__time" dateTime={new Date(at).toISOString()}>
                {formatTime(at)}
            </time>
        </div>
    );
}

const DOUBLE_CLICK_IGNORE_SELECTOR = [
    ".poph-conv-msg__card",
    ".poph-msg-actions",
    ".poph-reaction-trigger",
    ".poph-reply-quote",
    "a",
    "button",
    "img",
    "video",
    "audio",
    "input",
    "textarea",
    "select",
    "[role='button']",
    "[role='link']",
    "[role='menu']",
    "[role='menuitem']",
].join(", ");

export type ReplyMessage = ConversationMessage & ReplyFields;

export type ConversationMessageProps = {
    message: ReplyMessage;
    orgId: string;
    conversationId: string;
    clientName: string;
    agentName: string;
    actorName: string;
    channel?: string | null;
    avatarVersions?: MessageAvatarVersions;
    agentId?: string | null;
    agentAvatarVersion?: string | null;
    agentAvatarBorderColor?: string | null;
    reactions?: MessageReactionControls;
    replyContext?: ReplySummaryContext;
    onReply?: (target: ReplyTarget) => void;
    onJump?: (reply: MessageReply) => void;
    showActions?: boolean;
};

export function ConversationMessage({
    message,
    orgId,
    conversationId,
    clientName,
    agentName,
    actorName,
    channel = null,
    avatarVersions,
    agentId,
    agentAvatarVersion,
    agentAvatarBorderColor,
    reactions,
    replyContext,
    onReply,
    onJump,
    showActions = false,
}: ConversationMessageProps) {
    const { translate: t, locale } = useI18n();
    const [layer, setLayer] = useState<"none" | "quick" | "picker">("none");
    const [sheetOpen, setSheetOpen] = useState(false);
    const triggerRef = useRef<HTMLButtonElement | null>(null);
    const pillRef = useRef<HTMLButtonElement | null>(null);
    const pressTimer = useRef<number | undefined>(undefined);
    const pressStart = useRef<{ x: number; y: number } | null>(null);
    const longPressed = useRef(false);
    const side = messageSide(message);
    const fallback =
        side === "in"
            ? clientName
            : side === "agent"
              ? agentName
              : side === "system"
                ? ""
                : actorName;
    const name =
        message.origin === "device"
            ? t("conversation.authorDevice")
            : authorName(message, fallback);
    const attachments = parseAttachments(message.attachments);
    const rawText = message.text?.trim() ?? "";
    const text = translateUnsupportedText(rawText, locale) ?? rawText;
    const dialect = channel === "whatsapp" && message.direction === "in" ? "whatsapp" : "markdown";
    let headPhoto: MessageHeadPhoto | null = null;
    if (channel === "whatsapp" && side !== "system" && side !== "agent") {
        if (side === "in") {
            const version = normalizeAvatarVersion(avatarVersions?.contact);
            if (version !== null) headPhoto = { kind: "contact", version };
        } else if (message.origin === "device") {
            const version = normalizeAvatarVersion(avatarVersions?.account);
            if (version !== null) headPhoto = { kind: "account", version };
        }
    }
    const groups = messageReactions(message);
    const own = ownReaction(groups);
    const canReact = (message.can_react ?? false) && reactions !== undefined;
    const reply = message.reply ?? null;
    const canReply = message.can_reply === true && onReply !== undefined;
    const replyFallbackName =
        side === "in"
            ? clientName
            : side === "agent"
              ? agentName
              : side === "human"
                ? actorName
                : "";
    const emitReply = () => {
        if (!canReply || onReply === undefined) return;
        onReply(targetFromMessage(message, { fallbackAuthorName: replyFallbackName }));
    };
    const hasMenu = reactions !== undefined || canReply || showActions;
    const onRowDoubleClick = (event: ReactMouseEvent<HTMLLIElement>) => {
        if (!canReply) return;
        const selection =
            typeof window !== "undefined" ? (window.getSelection?.()?.toString() ?? "") : "";
        if (selection.trim() !== "") return;
        const target = event.target as Element | null;
        if (target === null || typeof target.closest !== "function") return;
        if (target.closest(DOUBLE_CLICK_IGNORE_SELECTOR) !== null) return;
        event.preventDefault();
        emitReply();
    };

    const clearPress = () => {
        if (pressTimer.current !== undefined) globalThis.clearTimeout(pressTimer.current);
        pressTimer.current = undefined;
        pressStart.current = null;
    };

    const openQuick = () => {
        if (!canReact) return;
        longPressed.current = true;
        try {
            globalThis.navigator?.vibrate?.(10);
        } catch {
            longPressed.current = true;
        }
        setSheetOpen(false);
        setLayer("quick");
    };

    const onPointerDown = (event: ReactPointerEvent<HTMLElement>) => {
        longPressed.current = false;
        if (event.pointerType !== "touch" && event.pointerType !== "pen") return;
        if (!canReact) return;
        pressStart.current = { x: event.clientX, y: event.clientY };
        clearPress();
        pressStart.current = { x: event.clientX, y: event.clientY };
        pressTimer.current = globalThis.setTimeout(openQuick, LONG_PRESS_MS);
    };

    const onPointerMove = (event: ReactPointerEvent<HTMLElement>) => {
        const start = pressStart.current;
        if (start === null) return;
        const moved = Math.hypot(event.clientX - start.x, event.clientY - start.y);
        if (moved > LONG_PRESS_MOVE_PX) clearPress();
    };

    const closeLayer = (focusTarget: "trigger" | "pill") => {
        setLayer("none");
        setSheetOpen(false);
        const restore = focusTarget === "pill" ? pillRef.current : triggerRef.current;
        globalThis.setTimeout(() => restore?.focus(), 0);
    };

    const choose = (emoji: string) => {
        reactions?.onChoose(message.id, emoji);
        setLayer("none");
        globalThis.setTimeout(() => triggerRef.current?.focus(), 0);
    };

    return (
        <li
            className={`poph-conv-msg poph-conv-msg--${side}`}
            data-message-id={message.id}
            tabIndex={-1}
            onDoubleClick={onRowDoubleClick}
        >
            <div className="poph-conv-msg__main">
                <div className="poph-conv-msg__row">
                    <article
                        className="poph-conv-msg__card"
                        aria-busy={reactions?.pending || undefined}
                        onPointerDown={onPointerDown}
                        onPointerMove={onPointerMove}
                        onPointerUp={clearPress}
                        onPointerCancel={clearPress}
                        onContextMenu={(event) => {
                            if (longPressed.current) event.preventDefault();
                        }}
                    >
                        <MessageHead
                            side={side}
                            name={name}
                            at={message.created_at}
                            orgId={orgId}
                            conversationId={conversationId}
                            photo={headPhoto}
                            agentId={agentId}
                            agentAvatarVersion={agentAvatarVersion}
                            agentAvatarBorderColor={agentAvatarBorderColor}
                        />
                        {reply !== null && (
                            <ReplyQuote
                                reply={reply}
                                context={replyContext}
                                onJump={onJump === undefined ? undefined : () => onJump(reply)}
                            />
                        )}
                        {text !== "" && (
                            <div className="poph-conv-msg__text">
                                <MessageText text={text} dialect={dialect} />
                            </div>
                        )}
                        <Attachments
                            attachments={attachments}
                            orgId={orgId}
                            conversationId={conversationId}
                        />
                        {reply?.delivery === "skipped" && (
                            <p className="poph-reply-skipped">
                                <IconInfo size={12} aria-hidden="true" />
                                <span>{t("conversation.reply.notDelivered")}</span>
                            </p>
                        )}
                    </article>
                    {(reactions !== undefined || hasMenu) && (
                        <div className="poph-conv-msg__actions">
                            {reactions !== undefined && (
                                <ReactionTrigger
                                    ref={triggerRef}
                                    authorName={name === "" ? "—" : name}
                                    canReact={canReact}
                                    hasOwnReaction={own !== null}
                                    expanded={layer !== "none"}
                                    onClick={() => {
                                        setSheetOpen(false);
                                        setLayer((current) =>
                                            current === "none" ? "quick" : "none",
                                        );
                                    }}
                                />
                            )}
                            {hasMenu && (
                                <MessageActions
                                    side={side}
                                    canReply={canReply}
                                    canReact={canReact}
                                    copyText={rawText}
                                    onReply={emitReply}
                                    onReact={
                                        canReact
                                            ? () => {
                                                  setSheetOpen(false);
                                                  setLayer("quick");
                                              }
                                            : undefined
                                    }
                                />
                            )}
                        </div>
                    )}
                </div>
                {layer === "quick" && canReact && (
                    <QuickReactions
                        currentEmoji={own}
                        onChoose={choose}
                        onMore={() => setLayer("picker")}
                        onClose={() => closeLayer("trigger")}
                        anchorRef={triggerRef}
                        align={side === "in" ? "start" : "end"}
                    />
                )}
                {groups.length > 0 && (
                    <ReactionPill
                        ref={pillRef}
                        groups={groups}
                        busy={reactions?.pending ?? false}
                        onOpen={() => {
                            setLayer("none");
                            setSheetOpen(true);
                        }}
                    />
                )}
                {reactions?.error !== null && reactions?.error !== undefined && (
                    <p className="poph-reaction-error" role="alert">
                        <span>
                            {t("conversation.reactions.errorTitle")}.{" "}
                            {t(reactions.error.key)} {t("conversation.reactions.rollbackBody")}
                        </span>
                        <SofaButton
                            variant="subtle"
                            size="sm"
                            onClick={() => reactions.onRetry(message.id)}
                        >
                            {t("conversation.reactions.retry")}
                        </SofaButton>
                    </p>
                )}
            </div>
            {reactions !== undefined && side !== "system" && (
                <>
                    <EmojiPicker
                        open={layer === "picker"}
                        onOpenChange={(open) => {
                            if (!open) closeLayer("trigger");
                        }}
                        onSelect={choose}
                        selected={own ?? undefined}
                    />
                    <ReactionSheet
                        open={sheetOpen}
                        groups={groups}
                        canReact={canReact}
                        onOpenChange={(open) => {
                            if (!open) closeLayer("pill");
                        }}
                        onRemoveOwn={() => {
                            if (own !== null) reactions.onChoose(message.id, own);
                        }}
                    />
                </>
            )}
        </li>
    );
}

export type SystemEventProps = {
    message: ConversationMessage;
};

export function SystemEvent({ message }: SystemEventProps) {
    const text = message.text?.trim() ?? "";
    if (text === "") return null;
    return (
        <li className="poph-conv-system" role="separator" data-message-id={message.id}>
            <span className="poph-conv-system__line" aria-hidden="true" />
            <span className="poph-conv-system__text">
                {text} · {formatTime(message.created_at)}
            </span>
            <span className="poph-conv-system__line" aria-hidden="true" />
        </li>
    );
}

export type StreamingMessageProps = {
    agentName: string;
    tools: string[];
    orgId?: string;
    agentId?: string | null;
    agentAvatarVersion?: string | null;
    agentAvatarBorderColor?: string | null;
};

export function StreamingMessage({
    agentName,
    tools,
    orgId,
    agentId,
    agentAvatarVersion,
    agentAvatarBorderColor,
}: StreamingMessageProps) {
    const { translate: t } = useI18n();
    return (
        <li className="poph-conv-msg poph-conv-msg--agent poph-conv-msg--streaming">
            <article className="poph-conv-msg__card" aria-busy="true">
                <MessageHead
                    side="agent"
                    name={agentName}
                    at={Date.now()}
                    orgId={orgId}
                    agentId={agentId}
                    agentAvatarVersion={agentAvatarVersion}
                    agentAvatarBorderColor={agentAvatarBorderColor}
                />
                {tools.map((tool, index) => (
                    <p className="poph-conv-msg__event" key={`${tool}-${index}`}>
                        {t("conversation.toolRunning", { name: tool })}
                    </p>
                ))}
                <p className="poph-conv-msg__text">
                    <span className="poph-conv-msg__streaming">
                        {t("conversation.streamingLabel")}
                    </span>
                    <span className="poph-conv-msg__caret" aria-hidden="true">
                        ▌
                    </span>
                </p>
            </article>
        </li>
    );
}
