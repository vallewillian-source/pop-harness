import { useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { SofaAvatar, SofaButton, SofaIcon } from "@sofacoding/sofa-ui";
import type { AvatarKind, MessageAvatarVersions } from "../../api/avatars";
import { normalizeAvatarVersion } from "../../api/avatars";
import { attachmentPath, type ConversationAttachment, type ConversationMessage } from "../../api/conversation";
import { useAvatarSource } from "../../hooks/useAvatarSource";
import { formatTime } from "../../i18n/format";
import { useI18n } from "../../i18n";
import { EmojiPicker } from "../emoji/EmojiPicker";
import {
    authorName,
    authorTagKey,
    messageReactions,
    messageSide,
    ownReaction,
    parseAttachments,
    type MessageSide,
} from "./conversationData";
import { MessageText } from "./message/MessageText";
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

function formatSize(bytes: number | null): string {
    if (bytes === null || !Number.isFinite(bytes) || bytes <= 0) return "";
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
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
    const { translate: t } = useI18n();
    if (attachments.length === 0) return null;
    return (
        <ul className="poph-conv-msg__files">
            {attachments.map((attachment, index) => {
                const url =
                    attachment.url ??
                    (attachment.id.startsWith("attachment-")
                        ? null
                        : attachmentPath(orgId, conversationId, attachment.id));
                const name = attachment.name ?? t("conversation.attachmentName");
                const size = formatSize(attachment.sizeBytes);
                return (
                    <li className="poph-conv-msg__file" key={`${attachment.id}-${index}`}>
                        <span className="poph-conv-msg__file-icon">
                            <IconPaperclip />
                        </span>
                        {url === null ? (
                            <span className="poph-conv-msg__file-missing">
                                {name} · {t("conversation.attachmentMissing")}
                            </span>
                        ) : (
                            <span className="poph-conv-msg__file-body">
                                <a
                                    className="poph-conv-msg__file-link"
                                    href={url}
                                    target="_blank"
                                    rel="noreferrer"
                                >
                                    {name}
                                </a>
                                {size !== "" && (
                                    <span className="poph-conv-msg__file-size">{size}</span>
                                )}
                                <a
                                    className="poph-conv-msg__file-download"
                                    href={url}
                                    target="_blank"
                                    rel="noreferrer"
                                >
                                    {t("conversation.downloadAttachment")}
                                </a>
                            </span>
                        )}
                    </li>
                );
            })}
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
}: {
    side: MessageSide;
    name: string;
    at: number;
    orgId?: string;
    conversationId?: string;
    photo?: MessageHeadPhoto | null;
}) {
    const { translate: t } = useI18n();
    const avatarSrc = useAvatarSource({
        orgId: orgId ?? "",
        conversationId: conversationId ?? "",
        kind: photo?.kind ?? "contact",
        version: photo?.version ?? null,
    });
    return (
        <div className="poph-conv-msg__head">
            <SofaAvatar
                key={avatarSrc ?? "initials"}
                className="poph-conv-msg__avatar"
                name={name === "" ? "?" : name}
                src={avatarSrc}
                size={24}
                identity={IDENTITY[side]}
            />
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

export type ConversationMessageProps = {
    message: ConversationMessage;
    orgId: string;
    conversationId: string;
    clientName: string;
    agentName: string;
    actorName: string;
    channel?: string | null;
    avatarVersions?: MessageAvatarVersions;
    reactions?: MessageReactionControls;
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
    reactions,
}: ConversationMessageProps) {
    const { translate: t } = useI18n();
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
    const name = authorName(message, fallback);
    const attachments = parseAttachments(message.attachments);
    const text = message.text?.trim() ?? "";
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
                        />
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
                    </article>
                    {reactions !== undefined && (
                        <ReactionTrigger
                            ref={triggerRef}
                            authorName={name === "" ? "—" : name}
                            canReact={canReact}
                            hasOwnReaction={own !== null}
                            expanded={layer !== "none"}
                            onClick={() => {
                                setSheetOpen(false);
                                setLayer((current) => (current === "none" ? "quick" : "none"));
                            }}
                        />
                    )}
                </div>
                {layer === "quick" && canReact && (
                    <QuickReactions
                        currentEmoji={own}
                        onChoose={choose}
                        onMore={() => setLayer("picker")}
                        onClose={() => closeLayer("trigger")}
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
};

export function StreamingMessage({ agentName, tools }: StreamingMessageProps) {
    const { translate: t } = useI18n();
    return (
        <li className="poph-conv-msg poph-conv-msg--agent poph-conv-msg--streaming">
            <article className="poph-conv-msg__card" aria-busy="true">
                <MessageHead side="agent" name={agentName} at={Date.now()} />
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
