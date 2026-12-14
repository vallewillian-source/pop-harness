import { forwardRef } from "react";
import { SofaIcon } from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";

export type ReactionTriggerProps = {
    authorName: string;
    canReact: boolean;
    hasOwnReaction: boolean;
    expanded: boolean;
    onClick: () => void;
};

export const ReactionTrigger = forwardRef<HTMLButtonElement, ReactionTriggerProps>(
    function ReactionTrigger({ authorName, canReact, hasOwnReaction, expanded, onClick }, ref) {
        const { translate: t } = useI18n();
        const label = t("conversation.reactions.triggerLabel", { author: authorName });
        return (
            <button
                ref={ref}
                type="button"
                className="poph-reaction-trigger"
                aria-label={label}
                aria-expanded={expanded}
                aria-haspopup="true"
                aria-pressed={hasOwnReaction || undefined}
                aria-disabled={canReact ? undefined : true}
                tabIndex={canReact ? 0 : -1}
                title={canReact ? label : t("conversation.reactions.readOnlyHint")}
                data-can-react={canReact || undefined}
                onClick={() => {
                    if (canReact) onClick();
                }}
            >
                <SofaIcon size={18} aria-hidden="true">
                    <circle cx="12" cy="12" r="10" />
                    <path d="M8 14s1.5 2 4 2 4-2 4-2" />
                    <line x1="9" x2="9.01" y1="9" y2="9" />
                    <line x1="15" x2="15.01" y1="9" y2="9" />
                </SofaIcon>
                {!canReact && (
                    <span className="poph-visually-hidden">
                        {t("conversation.reactions.readOnlyHint")}
                    </span>
                )}
            </button>
        );
    },
);
