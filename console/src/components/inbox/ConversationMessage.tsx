import { SofaAvatar, SofaIcon } from "@sofacoding/sofa-ui";
import { attachmentPath, type ConversationAttachment, type ConversationMessage } from "../../api/conversation";
import { formatTime } from "../../i18n/format";
import { useI18n } from "../../i18n";
import { authorName, authorTagKey, messageSide, parseAttachments, type MessageSide } from "./conversationData";
import { MessageText } from "./message/MessageText";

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

function MessageHead({
    side,
    name,
    at,
}: {
    side: MessageSide;
    name: string;
    at: number;
}) {
    const { translate: t } = useI18n();
    return (
        <div className="poph-conv-msg__head">
            <SofaAvatar
                className="poph-conv-msg__avatar"
                name={name === "" ? "?" : name}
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
};

export function ConversationMessage({
    message,
    orgId,
    conversationId,
    clientName,
    agentName,
    actorName,
    channel = null,
}: ConversationMessageProps) {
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

    return (
        <li
            className={`poph-conv-msg poph-conv-msg--${side}`}
            data-message-id={message.id}
        >
            <article className="poph-conv-msg__card">
                <MessageHead side={side} name={name} at={message.created_at} />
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
