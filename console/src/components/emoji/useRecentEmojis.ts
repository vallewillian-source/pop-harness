import { useCallback, useState } from "react";

const RECENTS_KEY = "poph-console.emoji-recents";
const TONE_KEY = "poph-console.emoji-tone";
const LIMIT_RECENTS = 32;

export const DEFAULT_RECENTS = ["👍", "❤️", "😂", "😮", "😢", "🙏"];

function readRecents(): string[] {
    try {
        const raw = globalThis.localStorage?.getItem(RECENTS_KEY);
        if (raw === null || raw === undefined) return [...DEFAULT_RECENTS];
        const parsed: unknown = JSON.parse(raw);
        if (!Array.isArray(parsed)) return [...DEFAULT_RECENTS];
        const items = parsed.filter((value): value is string => typeof value === "string");
        return items.length > 0 ? items : [...DEFAULT_RECENTS];
    } catch {
        return [...DEFAULT_RECENTS];
    }
}

function readTone(): number {
    try {
        const raw = globalThis.localStorage?.getItem(TONE_KEY);
        const value = raw === null || raw === undefined ? 0 : Number.parseInt(raw, 10);
        return Number.isFinite(value) && value >= 0 && value <= 5 ? value : 0;
    } catch {
        return 0;
    }
}

export function useRecentEmojis() {
    const [recents, setRecents] = useState<string[]>(readRecents);
    const [tone, setToneState] = useState<number>(readTone);

    const pushRecent = useCallback((unicode: string) => {
        setRecents((previous) => {
            const next = [unicode, ...previous.filter((item) => item !== unicode)].slice(
                0,
                LIMIT_RECENTS,
            );
            try {
                globalThis.localStorage?.setItem(RECENTS_KEY, JSON.stringify(next));
            } catch {
                return next;
            }
            return next;
        });
    }, []);

    const setTone = useCallback((value: number) => {
        const normalized = value >= 0 && value <= 5 ? Math.trunc(value) : 0;
        setToneState(normalized);
        try {
            globalThis.localStorage?.setItem(TONE_KEY, String(normalized));
        } catch {
            return;
        }
    }, []);

    return { recents, pushRecent, tone, setTone };
}
