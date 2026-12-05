import { Link } from "react-router-dom";
import {
    IconBot,
    IconCheck,
    IconClock,
    SofaAvatar,
    SofaButton,
    SofaCountChip,
} from "@sofacoding/sofa-ui";
import type { InboxConversation } from "../../api/inbox";
import { useI18n } from "../../i18n";
import {
    channelKey,
    conversationName,
    conversationTimestamp,
    ownerKind,
    relativeStamp,
    waitingMinutes,
    type InboxOwnerKind,
} from "./inboxData";

const OWNER_CLASS: Record<InboxOwnerKind, string> = {
    "human-you": "human",
    "human-other": "human",
    ai: "ai",
    queue: "queue",
    closed: "closed",
};

const OWNER_TEXT_CLASS: Record<InboxOwnerKind, string> = {
    "human-you": "human",
    "human-other": "human",
    ai: "ai",
    queue: "queue",
    closed: "closed",
};

export type InboxConvItemProps = {
    conversation: InboxConversation;
    actorId: string | null;
    actorName: string;
    departmentName?: string;
    now: number;
    selected?: boolean;
    keyboardActive?: boolean;
    typing?: boolean;
    assuming?: boolean;
    onAssume?: (conversation: InboxConversation) => void;
};

function initials(name: string): string {
    const words = name
        .trim()
        .split(/\s+/)
        .filter((word) => word !== "");
    if (words.length === 0) return "?";
    const first = words[0] ?? "";
    const last = words.length > 1 ? (words[words.length - 1] ?? "") : "";
    const value = `${first.charAt(0)}${last.charAt(0)}`.toUpperCase();
    return value === "" ? "?" : value;
}

function previewAuthor(
    conversation: InboxConversation,
    actorName: string,
    t: ReturnType<typeof useI18n>["translate"],
): { author: string | null; text: string } {
    const last = conversation.last_message;
    const text = last?.text?.trim() ?? "";
    if (text === "") {
        const summary = conversation.summary?.trim() ?? "";
        return { author: null, text: summary === "" ? t("inbox.noPreview") : summary };
    }
    const origin = last?.origin ?? "client";
    if (origin === "client" || origin === "system") return { author: null, text };
    if (origin === "agent") {
        const name =
            last?.author_name?.trim() ||
            conversation.agent?.name?.trim() ||
            conversation.agent_name?.trim() ||
            "";
        return {
            author: name === "" ? t("inbox.ownerAiFallback") : name,
            text,
        };
    }
    const author = last?.author_name?.trim() ?? "";
    if (author === "") return { author: null, text };
    if (actorName.trim() !== "" && author === actorName.trim()) {
        return { author: t("inbox.previewYou"), text };
    }
    return { author, text };
}

export function InboxConvItem({
    conversation,
    actorId,
    actorName,
    departmentName,
    now,
    selected = false,
    keyboardActive = false,
    typing = false,
    assuming = false,
    onAssume,
}: InboxConvItemProps) {
    const { translate: t } = useI18n();
    const owner = ownerKind(conversation, actorId);
    const name = conversationName(conversation);
    const at = conversationTimestamp(conversation);
    const unread = conversation.unread ?? 0;
    const channel = channelKey(conversation.channel);
    const meta = [
        channel === null ? conversation.channel : t(channel),
        departmentName,
    ]
        .filter((value): value is string => value !== undefined && value !== "")
        .join(" · ");
    const preview = previewAuthor(conversation, actorName, t);
    const agentName =
        conversation.agent?.name?.trim() ||
        conversation.agent_name?.trim() ||
        t("inbox.ownerAiFallback");
    const assigneeName =
        conversation.assignee?.name?.trim() ||
        (owner === "human-you" ? actorName.trim() : "");
    const closedBy =
        conversation.closed_by?.name?.trim() || conversation.closed_by_name?.trim() || "";
    const waiting = waitingMinutes(conversation, now);
    const to = `/orgs/${encodeURIComponent(conversation.org_id)}/inbox/${encodeURIComponent(
        conversation.id,
    )}`;
    const canAssume = owner === "queue" && onAssume !== undefined;
    const liClassName = [
        "poph-conv-item",
        `poph-conv-item--${OWNER_CLASS[owner]}`,
        selected ? "poph-conv-item--selected" : "",
        keyboardActive ? "poph-conv-item--cursor" : "",
        unread > 0 ? "poph-conv-item--unread" : "poph-conv-item--read",
    ]
        .filter((value) => value !== "")
        .join(" ");

    const showTyping = owner === "ai" && typing;

    return (
        <li className={liClassName} data-conversation-id={conversation.id}>
            <Link
                to={to}
                className="poph-conv-item__row"
                aria-label={t("inbox.openConversation", {
                    name: name === "" ? "?" : name,
                })}
                aria-current={selected ? "page" : undefined}
            >
                <SofaAvatar
                    name={name === "" ? "?" : name}
                    size={32}
                    className="poph-conv-item__avatar"
                />
                <span className="poph-conv-item__body">
                    <span className="poph-conv-item__line">
                        <span className="poph-conv-item__name">
                            {name === "" ? "—" : name}
                        </span>
                        <time className="poph-conv-item__time">
                            {relativeStamp(at, now, t)}
                        </time>
                    </span>
                    <span className="poph-conv-item__line poph-conv-item__previewline">
                        <span className="poph-conv-item__preview">
                            {preview.author !== null && (
                                <span className="poph-conv-item__author">
                                    {preview.author}:{" "}
                                </span>
                            )}
                            {preview.text}
                        </span>
                        {unread > 0 && (
                            <SofaCountChip
                                className={
                                    owner === "human-you"
                                        ? "poph-conv-item__unread poph-conv-item__unread--attention"
                                        : "poph-conv-item__unread"
                                }
                            >
                                {unread}
                            </SofaCountChip>
                        )}
                    </span>
                    <span className="poph-conv-item__line poph-conv-item__ownerline">
                        <span
                            className={`poph-conv-item__owner poph-conv-item__owner--${
                                OWNER_TEXT_CLASS[owner]
                            }`}
                        >
                            <OwnerMark
                                owner={owner}
                                name={
                                    owner === "human-you"
                                        ? actorName.trim() === ""
                                            ? t("inbox.ownerHumanYouShort")
                                            : actorName
                                        : assigneeName
                                }
                            />
                            <span className="poph-conv-item__ownerword">
                                {ownerWord(
                                    owner,
                                    agentName,
                                    assigneeName,
                                    waiting,
                                    closedBy,
                                    t,
                                )}
                            </span>
                            {showTyping && (
                                <span className="poph-conv-item__typing">
                                    {t("inbox.ownerTyping")}
                                </span>
                            )}
                        </span>
                        <span className="poph-conv-item__meta">{meta}</span>
                    </span>
                </span>
            </Link>
            {canAssume && (
                <SofaButton
                    variant="primary"
                    size="sm"
                    className="poph-conv-item__assume"
                    loading={assuming}
                    onClick={() => onAssume(conversation)}
                >
                    {t("inbox.assume")}
                </SofaButton>
            )}
        </li>
    );
}

function OwnerMark({ owner, name }: { owner: InboxOwnerKind; name: string }) {
    if (owner === "ai") {
        return (
            <span className="poph-conv-item__mark poph-conv-item__mark--ai" aria-hidden="true">
                <IconBot size={12} />
            </span>
        );
    }
    if (owner === "human-you" || owner === "human-other") {
        return (
            <span className="poph-conv-item__mark poph-conv-item__mark--human" aria-hidden="true">
                {initials(name)}
            </span>
        );
    }
    if (owner === "queue") {
        return (
            <span className="poph-conv-item__mark poph-conv-item__mark--queue" aria-hidden="true">
                <IconClock size={13} />
            </span>
        );
    }
    return (
        <span className="poph-conv-item__mark poph-conv-item__mark--closed" aria-hidden="true">
            <IconCheck size={13} />
        </span>
    );
}

function ownerWord(
    owner: InboxOwnerKind,
    agentName: string,
    assigneeName: string,
    waiting: number | null,
    closedBy: string,
    t: ReturnType<typeof useI18n>["translate"],
): string {
    switch (owner) {
        case "ai":
            return t("inbox.ownerAiLine", { name: agentName });
        case "human-you":
            return t("inbox.ownerYouLine");
        case "human-other":
            return assigneeName === ""
                ? t("inbox.ownerHumanLineFallback")
                : t("inbox.ownerHumanLine", { name: assigneeName });
        case "queue":
            return waiting === null
                ? t("inbox.ownerQueueTag")
                : t("inbox.waitingFor", { count: waiting });
        case "closed":
            return closedBy === ""
                ? t("inbox.ownerClosedLine")
                : t("inbox.ownerClosedBy", { name: closedBy });
    }
}
