import {
    useCallback,
    useEffect,
    useLayoutEffect,
    useRef,
    useState,
    type CSSProperties,
    type KeyboardEvent,
    type RefObject,
} from "react";
import { createPortal } from "react-dom";
import { useI18n } from "../../../i18n";
import { sameEmoji } from "../conversationData";
import { placeReactionBar, type PopoverAlign, type PopoverPlacement } from "./placement";

export const QUICK_REACTIONS = ["👍", "❤️", "😂", "😮", "😢", "🙏"] as const;

export type QuickReactionsProps = {
    currentEmoji: string | null;
    onChoose: (emoji: string) => void;
    onMore: () => void;
    onClose: () => void;
    anchorRef?: RefObject<HTMLElement | null>;
    align?: PopoverAlign;
};

export function QuickReactions({
    currentEmoji,
    onChoose,
    onMore,
    onClose,
    anchorRef,
    align = "start",
}: QuickReactionsProps) {
    const { translate: t } = useI18n();
    const [focusIndex, setFocusIndex] = useState(0);
    const [placement, setPlacement] = useState<PopoverPlacement | null>(null);
    const barRef = useRef<HTMLDivElement | null>(null);
    const count = QUICK_REACTIONS.length + 1;

    const measure = useCallback(() => {
        const anchor = anchorRef?.current;
        const bar = barRef.current;
        if (anchor === null || anchor === undefined || bar === null) return;
        const rect = anchor.getBoundingClientRect();
        setPlacement(
            placeReactionBar(
                { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom },
                { width: bar.offsetWidth, height: bar.offsetHeight },
                { width: window.innerWidth, height: window.innerHeight },
                align,
            ),
        );
    }, [anchorRef, align]);

    useLayoutEffect(() => {
        if (anchorRef === undefined) return;
        measure();
    }, [anchorRef, measure]);

    useEffect(() => {
        if (anchorRef === undefined) return;
        window.addEventListener("resize", measure);
        window.addEventListener("scroll", measure, true);
        return () => {
            window.removeEventListener("resize", measure);
            window.removeEventListener("scroll", measure, true);
        };
    }, [anchorRef, measure]);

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

    const portalStyle: CSSProperties | undefined =
        anchorRef === undefined
            ? undefined
            : placement === null
              ? { visibility: "hidden", top: 0, left: 0 }
              : { top: placement.top, left: placement.left };

    const bar = (
        <div
            ref={barRef}
            className={
                anchorRef === undefined
                    ? "poph-quick-reactions"
                    : "poph-quick-reactions poph-quick-reactions--portal"
            }
            role="toolbar"
            aria-label={t("conversation.reactions.quickBar")}
            style={portalStyle}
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

    if (anchorRef === undefined) return bar;
    return createPortal(bar, document.body);
}
