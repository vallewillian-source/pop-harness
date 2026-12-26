import type { Locale } from "../i18n/types";
import { catalogText, formatDurationMs } from "../media/mediaText";
import { replyPlainText } from "./replyTarget";
import type {
    MessageReply,
    ReplyAuthor,
    ReplyIcon,
    ReplyKind,
    ReplySummary,
    ReplySummaryContext,
    ReplyTarget,
} from "./types";

const KNOWN_KINDS: ReplyKind[] = [
    "text",
    "image",
    "video",
    "gif",
    "sticker",
    "voice",
    "audio",
    "document",
    "location",
    "contact",
    "poll",
    "other",
];

const COLOR_TOKEN_BY_AUTHOR_KIND: Record<string, string> = {
    contact: "--poph-reply-contact-ink",
    participant: "--poph-reply-contact-ink",
    agent: "--pop-info-strong",
    member: "--pop-identity-members",
    account: "--pop-success-text-card",
};

const MUTED_TOKEN = "--pop-text-muted-card";

function normalizeKind(kind: string): ReplyKind {
    return (KNOWN_KINDS as string[]).includes(kind) ? (kind as ReplyKind) : "other";
}

function participantLabel(author: ReplyAuthor | undefined, locale: Locale): string | null {
    const number = author?.participant_number;
    if (typeof number !== "number" || !Number.isFinite(number)) return null;
    return catalogText(locale, "conversation.reactions.participant", { number });
}

function authorDisplayName(
    author: ReplyAuthor,
    locale: Locale,
    context: ReplySummaryContext,
): string | null {
    const name = author?.name?.trim() ?? "";
    switch (author?.kind) {
        case "member":
            if (
                context.currentMemberId !== null &&
                context.currentMemberId !== undefined &&
                context.currentMemberId !== "" &&
                author.id !== null &&
                author.id === context.currentMemberId
            ) {
                return catalogText(locale, "conversation.reply.you");
            }
            return name !== "" ? name : null;
        case "account":
            return context.isOwnerPersonalLine === true
                ? catalogText(locale, "conversation.reply.youDevice")
                : catalogText(locale, "conversation.reply.device");
        case "agent":
            return name !== "" ? name : catalogText(locale, "conversation.ownerAiName");
        case "participant":
            return name !== "" ? name : participantLabel(author, locale);
        case "contact":
            return name !== "" ? name : null;
        default:
            return name !== "" ? name : participantLabel(author, locale);
    }
}

type Presentation = {
    icon: ReplyIcon | null;
    label: string;
    text: string;
    lineClamp: number;
};

function presentation(
    kind: ReplyKind,
    isProtected: boolean,
    plain: string,
    fileName: string | null,
    locale: Locale,
): Presentation {
    switch (kind) {
        case "text":
            return { icon: null, label: "", text: plain, lineClamp: 3 };
        case "image": {
            const label = catalogText(locale, "conversation.media.kind.image");
            return { icon: "image", label, text: plain !== "" ? plain : label, lineClamp: 2 };
        }
        case "video": {
            const label = catalogText(locale, "conversation.media.kind.video");
            return { icon: "video", label, text: plain !== "" ? plain : label, lineClamp: 2 };
        }
        case "gif": {
            const label = catalogText(locale, "conversation.reply.gif");
            return { icon: "gif", label, text: plain !== "" ? plain : label, lineClamp: 2 };
        }
        case "sticker": {
            const label = catalogText(locale, "conversation.media.kind.sticker");
            return { icon: "sticker", label, text: label, lineClamp: 2 };
        }
        case "voice": {
            const label = catalogText(locale, "conversation.media.badge.voice");
            return { icon: "voice", label, text: label, lineClamp: 2 };
        }
        case "audio": {
            const label = catalogText(locale, "conversation.media.kind.audio");
            return { icon: "audio", label, text: label, lineClamp: 2 };
        }
        case "document": {
            const label = catalogText(locale, "conversation.media.kind.document");
            const text = plain !== "" ? plain : fileName ?? label;
            return {
                icon: isProtected ? "lock" : "document",
                label,
                text,
                lineClamp: plain !== "" ? 2 : 1,
            };
        }
        case "location": {
            const label = catalogText(locale, "conversation.reply.location");
            return { icon: "location", label, text: label, lineClamp: 2 };
        }
        case "contact": {
            const label = catalogText(locale, "conversation.reply.contact");
            return { icon: "contact", label, text: label, lineClamp: 2 };
        }
        case "poll": {
            const label = catalogText(locale, "conversation.reply.poll");
            return { icon: "poll", label, text: label, lineClamp: 2 };
        }
        default: {
            const label = catalogText(locale, "conversation.reply.unsupported");
            return { icon: "other", label, text: label, lineClamp: 2 };
        }
    }
}

export function replyDurationSuffix(
    summary: Pick<ReplySummary, "text" | "label" | "duration">,
): string {
    if (summary.duration === "") return "";
    const separator = summary.text !== summary.label ? " · " : " ";
    return `${separator}${summary.duration}`;
}

export function replySummary(
    reply: MessageReply | ReplyTarget,
    locale: Locale,
    context: ReplySummaryContext = {},
): ReplySummary {
    const kind = normalizeKind(typeof reply.kind === "string" ? reply.kind : "other");
    const plain = replyPlainText(reply.text);
    const fileName = reply.file_name?.trim() ?? "";
    const durationMs =
        typeof reply.duration_ms === "number" && Number.isFinite(reply.duration_ms)
            ? reply.duration_ms
            : null;
    const author = reply.author;
    const authorEmpty =
        (author?.name?.trim() ?? "") === "" &&
        (author?.id ?? null) === null &&
        (author?.participant_number ?? null) === null;
    const noContent =
        plain === "" &&
        fileName === "" &&
        durationMs === null &&
        (reply.thumbnail ?? null) === null &&
        reply.protected !== true;
    const isUnavailable =
        noContent &&
        (kind === "text" ||
            (kind === "other" && author?.kind === "unknown" && authorEmpty));
    const messageId = reply.message_id ?? null;
    const state = "state" in reply ? reply.state : null;
    if (isUnavailable) {
        return {
            name: null,
            icon: null,
            text: catalogText(locale, "conversation.reply.unavailable"),
            label: "",
            duration: "",
            durationMs,
            colorToken: MUTED_TOKEN,
            kind,
            messageId,
            state,
            fileName: fileName !== "" ? fileName : null,
            protected: reply.protected === true,
            thumbnail: reply.thumbnail ?? null,
            isUnavailable: true,
            lineClamp: 3,
        };
    }
    const shown = presentation(
        kind,
        reply.protected === true,
        plain,
        fileName !== "" ? fileName : null,
        locale,
    );
    return {
        name: authorDisplayName(author, locale, context),
        icon: shown.icon,
        text: shown.text,
        label: shown.label,
        duration: formatDurationMs(durationMs),
        durationMs,
        colorToken: COLOR_TOKEN_BY_AUTHOR_KIND[author?.kind] ?? MUTED_TOKEN,
        kind,
        messageId,
        state,
        fileName: fileName !== "" ? fileName : null,
        protected: reply.protected === true,
        thumbnail: reply.thumbnail ?? null,
        isUnavailable: false,
        lineClamp: shown.lineClamp,
    };
}
