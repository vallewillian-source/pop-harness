import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { useI18n } from "../../../i18n";
import { sameEmoji } from "../conversationData";

export const QUICK_REACTIONS = ["👍", "❤️", "😂", "😮", "😢", "🙏"] as const;

export type QuickReactionsProps = {
    currentEmoji: string | null;
    onChoose: (emoji: string) => void;
    onMore: () => void;
    onClose: () => void;
};

export function QuickReactions({ currentEmoji, onChoose, onMore, onClose }: QuickReactionsProps) {
    const { translate: t } = useI18n();
    const [focusIndex, setFocusIndex] = useState(0);
    const barRef = useRef<HTMLDivElement | null>(null);
    const count = QUICK_REACTIONS.length + 1;

    useEffect(() => {
        const timer = globalThis.setTimeout(() => {
            barRef.current
                ?.querySelectorAll<HTMLButtonElement>(".poph-quick-reactions__item")[0]
                ?.focus();
        }, 0);
        return () => globalThis.clearTimeout(timer);
    }, []);

    const focusItem = (index: number) => {
        const next = Math.max(0, Math.min(index, count - 1));
        setFocusIndex(next);
        barRef.current
            ?.querySelectorAll<HTMLButtonElement>(".poph-quick-reactions__item")[next]
            ?.focus();
    };

    const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
        switch (event.key) {
            case "ArrowRight":
                event.preventDefault();
                focusItem(focusIndex + 1);
                break;
            case "ArrowLeft":
                event.preventDefault();
                focusItem(focusIndex - 1);
                break;
            case "ArrowDown":
                event.preventDefault();
                onMore();
                break;
            case "Home":
                event.preventDefault();
                focusItem(0);
                break;
            case "End":
                event.preventDefault();
                focusItem(count - 1);
                break;
            case "Escape":
                event.preventDefault();
                onClose();
                break;
            default:
                break;
        }
    };

    return (
        <div
            ref={barRef}
            className="poph-quick-reactions"
            role="toolbar"
            aria-label={t("conversation.reactions.quickBar")}
            onKeyDown={onKeyDown}
        >
            {QUICK_REACTIONS.map((emoji, index) => {
                const selected = sameEmoji(currentEmoji, emoji);
                return (
                    <button
                        key={emoji}
                        type="button"
                        className={
                            selected
                                ? "poph-quick-reactions__item poph-quick-reactions__item--selected"
                                : "poph-quick-reactions__item"
                        }
                        aria-label={emoji}
                        aria-pressed={selected || undefined}
                        title={selected ? t("conversation.reactions.selected") : emoji}
                        tabIndex={index === focusIndex ? 0 : -1}
                        onFocus={() => setFocusIndex(index)}
                        onClick={() => onChoose(emoji)}
                    >
                        {emoji}
                    </button>
                );
            })}
            <button
                type="button"
                className="poph-quick-reactions__item poph-quick-reactions__item--more"
                aria-label={t("conversation.reactions.more")}
                title={t("conversation.reactions.more")}
                tabIndex={QUICK_REACTIONS.length === focusIndex ? 0 : -1}
                onFocus={() => setFocusIndex(QUICK_REACTIONS.length)}
                onClick={onMore}
            >
                +
            </button>
        </div>
    );
}
