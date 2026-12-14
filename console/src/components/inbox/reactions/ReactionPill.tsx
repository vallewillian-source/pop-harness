import { forwardRef } from "react";
import type { ReactionGroup } from "../../../api/conversation";
import { useI18n } from "../../../i18n";
import { ownReaction, reactionTotal } from "../conversationData";

export type ReactionPillProps = {
    groups: ReactionGroup[];
    busy: boolean;
    onOpen: () => void;
};

export const ReactionPill = forwardRef<HTMLButtonElement, ReactionPillProps>(function ReactionPill(
    { groups, busy, onOpen },
    ref,
) {
    const { translate: t } = useI18n();
    if (groups.length === 0) return null;
    const total = reactionTotal(groups);
    const own = ownReaction(groups);
    const visible = groups.slice(0, 3);
    const hiddenKinds = groups.length - visible.length;
    const detail = groups
        .map((group) => t("conversation.reactions.pillDetail", { emoji: group.emoji, count: group.count }))
        .join(", ");
    const label = t("conversation.reactions.pillLabel", { count: total, detail });

    return (
        <button
            ref={ref}
            type="button"
            className="poph-reaction-pill"
            aria-label={label}
            aria-busy={busy || undefined}
            data-own={own !== null || undefined}
            onClick={onOpen}
        >
            {visible.map((group) => (
                <span
                    key={group.emoji}
                    className="poph-reaction-pill__item"
                    data-own={
                        own !== null &&
                        group.reactors.some((reactor) => reactor.kind === "account")
                            ? true
                            : undefined
                    }
                >
                    <span aria-hidden="true">{group.emoji}</span> {group.count}
                </span>
            ))}
            {hiddenKinds > 0 && (
                <span className="poph-reaction-pill__item poph-reaction-pill__item--more">
                    {t("conversation.reactions.moreCount", { count: hiddenKinds })}
                </span>
            )}
            {groups.length > 1 && (
                <span className="poph-reaction-pill__total">
                    {t("conversation.reactions.total", { count: total })}
                </span>
            )}
        </button>
    );
});
