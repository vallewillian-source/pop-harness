import { IconClose, SofaIconButton } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { replySummary } from "../../replies/replySummary";
import type { ReplySummaryContext, ReplyTarget } from "../../replies/types";
import { ReplyQuote } from "./message/ReplyQuote";

export type ReplyBannerProps = {
    target: ReplyTarget;
    context?: ReplySummaryContext;
    onCancel: () => void;
};

export function ReplyBanner({ target, context, onCancel }: ReplyBannerProps) {
    const { translate: t, locale } = useI18n();
    const summary = replySummary(target, locale, context);
    const announcement = t("conversation.reply.replyingTo", {
        name: summary.name ?? "",
    });
    const cancelLabel = t("conversation.reply.cancel");
    return (
        <div className="poph-reply-banner" role="group" aria-label={announcement}>
            <ReplyQuote reply={target} context={context} lineClamp={2} />
            <SofaIconButton
                size={32}
                className="poph-reply-banner__cancel"
                label={cancelLabel}
                title={cancelLabel}
                onClick={onCancel}
            >
                <IconClose size={16} aria-hidden="true" />
            </SofaIconButton>
            <span className="poph-reply-banner__announce" role="status" aria-live="polite">
                {announcement}
            </span>
        </div>
    );
}
