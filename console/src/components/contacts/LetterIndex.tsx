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
    const letters = ["#", ...ALPHABET];
    for (const section of sections) {
        if (!letters.includes(section.letter)) letters.push(section.letter);
    }
    return letters;
}

export function LetterIndex({ sections, currentLetter, onJump, className }: LetterIndexProps) {
    const { translate: t } = useI18n();
    const trackRef = useRef<HTMLSpanElement>(null);
    const pressedRef = useRef(false);
    const lastLetterRef = useRef<string | null>(null);
    const bubbleTimerRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
    const [pressed, setPressed] = useState(false);
    const [keyboardLetter, setKeyboardLetter] = useState<string | null>(null);
    const [bubbleTop, setBubbleTop] = useState(0);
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

    const presentLetters = useMemo(() => letters.filter((letter) => countFor(letter) > 0), [letters, countFor]);

    const describe = useCallback(
        (letter: string) => {
            const count = countFor(letter);
            const phrase = t(count === 1 ? "contacts.letterCountOne" : "contacts.letterCountMany", {
                count,
            });
            const name = letter === "#" ? t("contacts.otherCharacters") : letter;
            return `${name}, ${phrase}`;
        },
        [countFor, t],
    );

    const jumpTo = useCallback(
        (letter: string, keepBubble: boolean) => {
            if (countFor(letter) <= 0) return;
            onJump(letter);
            setAnnouncement(describe(letter));
            if (keepBubble) {
                clearTimer();
                setBubble(letter);
            } else {
                hideBubbleSoon(letter);
            }
        },
        [countFor, onJump, describe, clearTimer, hideBubbleSoon],
    );

    function letterAtPosition(clientY: number): string | null {
        const track = trackRef.current;
        if (!track) return null;
        for (const slot of track.children) {
            if (clientY < slot.getBoundingClientRect().bottom) return slot.getAttribute("data-letter");
        }
        return letters.at(-1) ?? null;
    }

    const handlePointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
        if (event.button !== undefined && event.button !== 0) return;
        setKeyboardLetter(null);
        const track = trackRef.current;
        if (event.pointerType === "touch" && track && track.scrollHeight > track.clientHeight) return;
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

    const valueLetter = [bubble, keyboardLetter, currentLetter].find(
        (letter) => letter !== null && countFor(letter) > 0,
    ) ?? presentLetters[0] ?? "";
    const valueIndex = Math.max(0, presentLetters.indexOf(valueLetter));

    const handleKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
        let target: string | undefined;
        switch (event.key) {
            case "ArrowDown":
            case "ArrowRight":
                target = presentLetters[Math.min(presentLetters.length - 1, valueIndex + 1)];
                break;
            case "ArrowUp":
            case "ArrowLeft":
                target = presentLetters[Math.max(0, valueIndex - 1)];
                break;
            case "Home":
                target = presentLetters[0];
                break;
            case "End":
                target = presentLetters.at(-1);
                break;
            default:
                return;
        }
        event.preventDefault();
        if (target !== undefined) {
            setKeyboardLetter(target);
            jumpTo(target, false);
        }
    };

    useEffect(() => {
        const track = trackRef.current;
        const slot = track?.children[letters.indexOf(valueLetter)];
        if (!track || !(slot instanceof HTMLElement)) return;
        if (!pressedRef.current) {
            if (slot.offsetTop < track.scrollTop) track.scrollTop = slot.offsetTop;
            if (slot.offsetTop + slot.offsetHeight > track.scrollTop + track.clientHeight) {
                track.scrollTop = slot.offsetTop + slot.offsetHeight - track.clientHeight;
            }
        }
        setBubbleTop(slot.offsetTop + slot.offsetHeight / 2 - track.scrollTop);
    }, [letters, valueLetter, bubble]);

    const rootClass = [
        "poph-contacts-modal__index",
        pressed ? "poph-contacts-modal__index--pressed" : "",
        className ?? "",
    ]
        .filter(Boolean)
        .join(" ");

    return (
        <div
            className={rootClass}
            role="slider"
            tabIndex={0}
            aria-label={t("contacts.letterIndex")}
            aria-orientation="vertical"
            aria-valuemin={0}
            aria-valuemax={Math.max(0, presentLetters.length - 1)}
            aria-valuenow={valueIndex}
            aria-valuetext={valueLetter ? describe(valueLetter) : ""}
            data-testid="contacts-letter-index"
            onPointerDown={handlePointerDown}
            onPointerMove={handlePointerMove}
            onPointerUp={handlePointerEnd}
            onPointerCancel={handlePointerEnd}
            onKeyDown={handleKeyDown}
            onBlur={() => setKeyboardLetter(null)}
        >
            <span ref={trackRef} className="poph-contacts-modal__index-track" aria-hidden="true">
                {letters.map((letter) => {
                    const present = countFor(letter) > 0;
                    return (
                        <span
                            key={letter}
                            className={`poph-contacts-modal__index-letter${
                                present ? " poph-contacts-modal__index-letter--present" : ""
                            }`}
                            data-letter={letter}
                            data-current={letter === valueLetter}
                            title={present ? (letter === "#" ? t("contacts.jumpToOther") : t("contacts.jumpToLetter", { letter })) : undefined}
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
