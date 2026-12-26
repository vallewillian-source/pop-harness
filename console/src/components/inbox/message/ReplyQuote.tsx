import { SofaIcon } from "@sofacoding/sofa-ui";
import type { CSSProperties, ReactNode } from "react";
import { useI18n } from "../../../i18n";
import { replySummary } from "../../../replies/replySummary";
import type {
    MessageReply,
    ReplyIcon,
    ReplySummary,
    ReplySummaryContext,
    ReplyTarget,
} from "../../../replies/types";

const REPLY_ICON_PATHS: Record<ReplyIcon, ReactNode> = {
    image: (<><rect x="3" y="3" width="18" height="18" rx="3" /><circle cx="9" cy="9" r="1.6" /><path d="m21 15-4-4L6 21" /></>),
    video: (<><rect x="2" y="6" width="14" height="12" rx="2" /><path d="m16 10 6-3v10l-6-3" /></>),
    gif: (<><rect x="2" y="5" width="20" height="14" rx="3" /><path d="M9 10H7a1.6 1.6 0 0 0 0 4h2v-2M12.5 10v4M16 14v-4h2.5M16 12h2" /></>),
    sticker: (<><path d="M15 3H6a3 3 0 0 0-3 3v12a3 3 0 0 0 3 3h12a3 3 0 0 0 3-3V9z" /><path d="M15 3v4a2 2 0 0 0 2 2h4M8 13s1.2 2.5 4 2.5S16 13 16 13" /></>),
    voice: (<><rect x="9" y="2" width="6" height="12" rx="3" /><path d="M5 11a7 7 0 0 0 14 0M12 18v4" /></>),
    audio: (<><path d="M9 18V5l11-2v13" /><circle cx="6" cy="18" r="3" /><circle cx="17" cy="16" r="3" /></>),
    document: (<><path d="M14 2H7a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V7z" /><path d="M14 2v5h5M9 13h6M9 17h4" /></>),
    lock: (<><rect x="4" y="11" width="16" height="10" rx="2" /><path d="M8 11V7a4 4 0 0 1 8 0v4" /></>),
    location: (<><path d="M20 10c0 6-8 12-8 12S4 16 4 10a8 8 0 0 1 16 0z" /><circle cx="12" cy="10" r="3" /></>),
    contact: (<><circle cx="12" cy="8" r="4" /><path d="M4 21a8 8 0 0 1 16 0" /></>),
    poll: <path d="M5 20v-8M12 20V4M19 20v-5" />,
    other: (<><circle cx="12" cy="12" r="9" /><path d="M12 8v5M12 16.5v.01" /></>),
};

export function quoteLabelSummary(summary: ReplySummary): string {
    if (summary.isUnavailable) return summary.text;
    const distinctLabel = summary.label !== "" && summary.label !== summary.text;
    const body = distinctLabel ? `${summary.label}: ${summary.text}` : summary.text;
    if (summary.duration === "") return body;
    const separator = summary.text !== summary.label ? " · " : " ";
    return `${body}${separator}${summary.duration}`;
}

function durationSuffix(summary: ReplySummary): string {
    if (summary.duration === "") return "";
    return summary.text !== summary.label ? ` · ${summary.duration}` : ` ${summary.duration}`;
}

export type ReplyQuoteProps = {
    reply: MessageReply | ReplyTarget;
    context?: ReplySummaryContext;
    onJump?: (reply: MessageReply | ReplyTarget) => void;
    lineClamp?: number;
};

export function ReplyQuote({ reply, context, onJump, lineClamp }: ReplyQuoteProps) {
    const { translate: t, locale } = useI18n();
    const summary = replySummary(reply, locale, context);
    const interactive = onJump !== undefined && !summary.isUnavailable;
    const label = t("conversation.reply.quoteLabel", {
        name: summary.name ?? "",
        summary: quoteLabelSummary(summary),
    });
    const className = `poph-reply-quote${interactive ? " poph-reply-quote--interactive" : ""}${
        summary.isUnavailable ? " poph-reply-quote--unavailable" : ""
    }`;
    const lineStyle = {
        "--poph-reply-lines": lineClamp ?? summary.lineClamp,
    } as CSSProperties;
    const content = (
        <>
            <span className="poph-reply-quote__bar" aria-hidden="true" />
            <span className="poph-reply-quote__body">
                {summary.name !== null && !summary.isUnavailable && <span className="poph-reply-quote__name">{summary.name}</span>}
                <span className="poph-reply-quote__line" style={lineStyle}>
                    {summary.icon !== null && !summary.isUnavailable && (
                        <SofaIcon size={14} className="poph-reply-quote__icon" aria-hidden="true">
                            {REPLY_ICON_PATHS[summary.icon]}
                        </SofaIcon>
                    )}
                    {summary.isUnavailable ? <em>{summary.text}</em> : summary.text}
                    {summary.duration !== "" && (
                        <span className="poph-reply-quote__duration">{durationSuffix(summary)}</span>
                    )}
                </span>
            </span>
            {summary.thumbnail !== null && (
                <span
                    className={
                        summary.kind === "sticker"
                            ? "poph-reply-quote__thumb poph-reply-quote__thumb--sticker"
                            : "poph-reply-quote__thumb"
                    }
                >
                    <img
                        className="poph-reply-quote__thumb-image"
                        src={`data:${summary.thumbnail.mime};base64,${summary.thumbnail.data}`}
                        alt=""
                    />
                    {summary.kind === "video" && (
                        <span className="poph-reply-quote__play" aria-hidden="true">
                            <span className="poph-reply-quote__play-icon">
                                <SofaIcon size={10} aria-hidden="true">
                                    <path d="M7 4v16l13-8z" fill="currentColor" />
                                </SofaIcon>
                            </span>
                        </span>
                    )}
                </span>
            )}
        </>
    );
    const shared = {
        className,
        "data-author-token": summary.colorToken,
        "data-kind": summary.kind,
    };
    if (!interactive) {
        return <div {...shared}>{content}</div>;
    }
    return (
        <button {...shared} type="button" aria-label={label} onClick={() => onJump?.(reply)}>
            {content}
        </button>
    );
}
