import {
    useCallback,
    useEffect,
    useMemo,
    useRef,
    useState,
    type KeyboardEvent as ReactKeyboardEvent,
    type PointerEvent as ReactPointerEvent,
} from "react";
import type { ContactIndexSection } from "../../contacts/contactIndex";
import { useI18n } from "../../i18n";
import "../../styles/contacts-modal.css";

const ALPHABET = Array.from({ length: 26 }, (_, index) => String.fromCharCode(65 + index));
const BUBBLE_HOLD_MS = 600;

export type LetterIndexProps = {
    sections: readonly ContactIndexSection[];
    currentLetter: string;
    onJump: (letter: string) => void;
    className?: string;
};

function buildLetters(sections: readonly ContactIndexSection[]): string[] {
    const letters = [...ALPHABET];
    for (const section of sections) {
        if (section.letter !== "#" && !letters.includes(section.letter)) letters.push(section.letter);
    }
    letters.push("#");
    return letters;
}

export function LetterIndex({ sections, currentLetter, onJump, className }: LetterIndexProps) {
    const { translate: t } = useI18n();
    const containerRef = useRef<HTMLDivElement>(null);
    const pressedRef = useRef(false);
    const lastLetterRef = useRef<string | null>(null);
    const bubbleTimerRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
    const [pressed, setPressed] = useState(false);
    const [bubble, setBubble] = useState<string | null>(null);
    const [announcement, setAnnouncement] = useState("");

    const letters = useMemo(() => buildLetters(sections), [sections]);
    const counts = useMemo(() => {
        const map = new Map<string, number>();
        for (const section of sections) map.set(section.letter, section.count);
        return map;
    }, [sections]);

    const clearTimer = useCallback(() => {
        if (bubbleTimerRef.current !== undefined) {
            globalThis.clearTimeout(bubbleTimerRef.current);
            bubbleTimerRef.current = undefined;
        }
    }, []);

    const hideBubbleSoon = useCallback(
        (letter: string) => {
            clearTimer();
            setBubble(letter);
            bubbleTimerRef.current = globalThis.setTimeout(() => {
                bubbleTimerRef.current = undefined;
                setBubble(null);
            }, BUBBLE_HOLD_MS);
        },
        [clearTimer],
    );

    useEffect(
        () => () => {
            clearTimer();
        },
        [clearTimer],
    );

    const countFor = useCallback((letter: string) => counts.get(letter) ?? 0, [counts]);

    const announce = useCallback(
        (letter: string) => {
            const count = countFor(letter);
            const phrase = t(count === 1 ? "contacts.letterCountOne" : "contacts.letterCountMany", {
                count,
            });
            setAnnouncement(`${letter}, ${phrase}`);
        },
        [countFor, t],
    );

    const jumpTo = useCallback(
        (letter: string, keepBubble: boolean) => {
            if (countFor(letter) <= 0) return;
            onJump(letter);
            announce(letter);
            if (keepBubble) {
                clearTimer();
                setBubble(letter);
            } else {
                hideBubbleSoon(letter);
            }
        },
        [countFor, onJump, announce, clearTimer, hideBubbleSoon],
    );

    const letterAtPosition = useCallback(
        (clientY: number): string | null => {
            const element = containerRef.current;
            if (element === null) return null;
            const rect = element.getBoundingClientRect();
            const height = rect.height > 0 ? rect.height : letters.length * 16;
            if (height <= 0) return null;
            const slot = Math.min(
                letters.length - 1,
                Math.max(0, Math.floor(((clientY - rect.top) / height) * letters.length)),
            );
            return letters[slot] ?? null;
        },
        [letters],
    );

    const handlePointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
        if (event.button !== undefined && event.button !== 0) return;
        const letter = letterAtPosition(event.clientY);
        if (letter === null) return;
        pressedRef.current = true;
        setPressed(true);
        event.currentTarget.setPointerCapture?.(event.pointerId);
        lastLetterRef.current = letter;
        jumpTo(letter, true);
        event.preventDefault();
    };

    const handlePointerMove = (event: ReactPointerEvent<HTMLDivElement>) => {
        if (!pressedRef.current) return;
        const letter = letterAtPosition(event.clientY);
        if (letter === null) return;
        if (letter === lastLetterRef.current) {
            setBubble(letter);
            return;
        }
        lastLetterRef.current = letter;
        jumpTo(letter, true);
    };

    const handlePointerEnd = (event: ReactPointerEvent<HTMLDivElement>) => {
        if (!pressedRef.current) return;
        pressedRef.current = false;
        setPressed(false);
        event.currentTarget.releasePointerCapture?.(event.pointerId);
        const letter = bubble;
        if (letter !== null) hideBubbleSoon(letter);
    };

    const anchorLetter = useCallback((): string | null => {
        if (bubble !== null && countFor(bubble) > 0) return bubble;
        if (countFor(currentLetter) > 0) return currentLetter;
        return sections[0]?.letter ?? null;
    }, [bubble, currentLetter, countFor, sections]);

    const moveBy = useCallback(
        (direction: 1 | -1) => {
            const present = sections.map((section) => section.letter);
            if (present.length === 0) return;
            const anchor = anchorLetter();
            const position = anchor === null ? -1 : present.indexOf(anchor);
            let target: string | undefined;
            if (position === -1) {
                target = direction === 1 ? present[0] : present[present.length - 1];
            } else {
                target = present[Math.min(present.length - 1, Math.max(0, position + direction))];
            }
            if (target !== undefined) jumpTo(target, false);
        },
        [sections, anchorLetter, jumpTo],
    );

    const handleKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
        if (event.key === "ArrowDown" || event.key === "ArrowRight") {
            event.preventDefault();
            moveBy(1);
            return;
        }
        if (event.key === "ArrowUp" || event.key === "ArrowLeft") {
            event.preventDefault();
            moveBy(-1);
            return;
        }
        if (event.key === "Home") {
            event.preventDefault();
            const first = sections[0];
            if (first !== undefined) jumpTo(first.letter, false);
            return;
        }
        if (event.key === "End") {
            event.preventDefault();
            const last = sections[sections.length - 1];
            if (last !== undefined) jumpTo(last.letter, false);
        }
    };

    const valueLetter =
        countFor(currentLetter) > 0 ? currentLetter : (sections[0]?.letter ?? "");
    const valueIndex = Math.max(
        0,
        sections.findIndex((section) => section.letter === valueLetter),
    );
    const valueCount = countFor(valueLetter);
    const valueText =
        valueLetter === ""
            ? ""
            : `${valueLetter}, ${t(
                  valueCount === 1 ? "contacts.letterCountOne" : "contacts.letterCountMany",
                  { count: valueCount },
              )}`;
    const bubbleSlot = bubble === null ? 0 : Math.max(0, letters.indexOf(bubble));
    const bubbleTop = `${((bubbleSlot + 0.5) / letters.length) * 100}%`;
    const rootClass = [
        "poph-contacts-modal__index",
        pressed ? "poph-contacts-modal__index--pressed" : "",
        className ?? "",
    ]
        .filter(Boolean)
        .join(" ");

    return (
        <div
            ref={containerRef}
            className={rootClass}
            role="slider"
            tabIndex={0}
            aria-label={t("contacts.letterIndex")}
            aria-valuemin={0}
            aria-valuemax={Math.max(0, sections.length - 1)}
            aria-valuenow={valueIndex}
            aria-valuetext={valueText}
            data-testid="contacts-letter-index"
            onPointerDown={handlePointerDown}
            onPointerMove={handlePointerMove}
            onPointerUp={handlePointerEnd}
            onPointerCancel={handlePointerEnd}
            onKeyDown={handleKeyDown}
        >
            <span className="poph-contacts-modal__index-track" aria-hidden="true">
                {letters.map((letter) => {
                    const present = countFor(letter) > 0;
                    return (
                        <span
                            key={letter}
                            className={`poph-contacts-modal__index-letter${
                                present ? " poph-contacts-modal__index-letter--present" : ""
                            }`}
                            data-letter={letter}
                            data-present={present ? "true" : "false"}
                            onClick={() => {
                                if (present) jumpTo(letter, false);
                            }}
                        >
                            {letter}
                        </span>
                    );
                })}
            </span>
            {bubble !== null && (
                <span
                    className="poph-contacts-modal__bubble"
                    aria-hidden="true"
                    data-testid="contacts-letter-bubble"
                    style={{ top: bubbleTop }}
                >
                    {bubble}
                </span>
            )}
            <span
                className="poph-contacts-modal__visually-hidden"
                role="status"
                aria-live="polite"
                data-testid="contacts-letter-announcement"
            >
                {announcement}
            </span>
        </div>
    );
}
