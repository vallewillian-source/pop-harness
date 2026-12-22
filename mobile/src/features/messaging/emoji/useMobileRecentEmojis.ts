import { useCallback, useEffect, useRef, useState } from "react";
import { Platform } from "react-native";
import { platform, type KeyValueStorage } from "@console/platform";

export const RECENTS_STORAGE_KEY = "poph-console.emoji-recents";
export const RECENTS_LIMIT = 32;
export const DEFAULT_RECENTS: readonly string[] = ["👍", "❤️", "😂", "😮", "😢", "🙏"];

const ANDROID_RETRY_DELAY_MS = 25;
const ANDROID_MAX_ATTEMPTS = 20;

export type MobileRecentEmojisOptions = {
    key?: string;
    storage?: KeyValueStorage;
    androidRetryDelayMs?: number;
    androidMaxAttempts?: number;
};

export type MobileRecentEmojisState = {
    recents: string[];
    ready: boolean;
    pushRecent: (emoji: string) => void;
};

export function addRecent(recents: readonly string[], emoji: string): string[] {
    if (emoji === "") return [...recents].slice(0, RECENTS_LIMIT);
    return [emoji, ...recents.filter((item) => item !== emoji)].slice(0, RECENTS_LIMIT);
}

export function parseRecentList(raw: string | null): string[] | null {
    if (raw === null) return null;
    try {
        const parsed: unknown = JSON.parse(raw);
        if (!Array.isArray(parsed)) return null;
        const items = parsed.filter(
            (value): value is string => typeof value === "string" && value !== "",
        );
        if (items.length === 0) return null;
        return items.slice(0, RECENTS_LIMIT);
    } catch {
        return null;
    }
}

function safeGet(storage: KeyValueStorage, key: string): string | null {
    try {
        return storage.getItem(key);
    } catch {
        return null;
    }
}

function safeSet(storage: KeyValueStorage, key: string, value: string): void {
    try {
        storage.setItem(key, value);
    } catch {
        return;
    }
}

export function useMobileRecentEmojis(
    options: MobileRecentEmojisOptions = {},
): MobileRecentEmojisState {
    const key = options.key ?? RECENTS_STORAGE_KEY;
    const storageOption = options.storage;
    const resolveStorage = useCallback((): KeyValueStorage => {
        return storageOption ?? platform().storage;
    }, [storageOption]);
    const retryDelay = options.androidRetryDelayMs ?? ANDROID_RETRY_DELAY_MS;
    const maxAttempts = options.androidMaxAttempts ?? ANDROID_MAX_ATTEMPTS;
    const [recents, setRecents] = useState<string[]>(() => {
        const stored = parseRecentList(safeGet(resolveStorage(), key));
        if (stored !== null) return stored;
        if (Platform.OS === "android") return [];
        return [...DEFAULT_RECENTS];
    });
    const [ready, setReady] = useState<boolean>(() => {
        if (Platform.OS !== "android") return true;
        return parseRecentList(safeGet(resolveStorage(), key)) !== null;
    });
    const recentsRef = useRef<string[]>(recents);
    recentsRef.current = recents;
    const readyRef = useRef<boolean>(ready);
    const pendingRef = useRef<string[]>([]);

    const applyLoaded = useCallback(
        (stored: string[] | null) => {
            const pending = pendingRef.current;
            let next = stored === null ? [...DEFAULT_RECENTS] : [...stored];
            for (const emoji of pending) next = addRecent(next, emoji);
            pendingRef.current = [];
            readyRef.current = true;
            recentsRef.current = next;
            setRecents(next);
            setReady(true);
            if (pending.length > 0) {
                safeSet(resolveStorage(), key, JSON.stringify(next));
            }
        },
        [key, resolveStorage],
    );

    useEffect(() => {
        let active = true;
        let timer: ReturnType<typeof setTimeout> | undefined;
        const storage = resolveStorage();
        const stored = parseRecentList(safeGet(storage, key));
        if (stored !== null) {
            applyLoaded(stored);
            return () => {
                active = false;
            };
        }
        if (Platform.OS !== "android") {
            applyLoaded(null);
            return () => {
                active = false;
            };
        }
        let attempts = 0;
        const poll = () => {
            if (!active) return;
            const loaded = parseRecentList(safeGet(storage, key));
            if (loaded !== null) {
                applyLoaded(loaded);
                return;
            }
            attempts += 1;
            if (attempts >= maxAttempts) {
                applyLoaded(null);
                return;
            }
            timer = setTimeout(poll, retryDelay);
        };
        timer = setTimeout(poll, retryDelay);
        return () => {
            active = false;
            if (timer !== undefined) clearTimeout(timer);
        };
    }, [applyLoaded, key, maxAttempts, resolveStorage, retryDelay]);

    const pushRecent = useCallback(
        (emoji: string) => {
            if (emoji === "") return;
            if (!readyRef.current) {
                pendingRef.current = [...pendingRef.current, emoji];
            }
            const next = addRecent(recentsRef.current, emoji);
            recentsRef.current = next;
            setRecents(next);
            if (readyRef.current) {
                safeSet(resolveStorage(), key, JSON.stringify(next));
            }
        },
        [key, resolveStorage],
    );

    return { recents, ready, pushRecent };
}
