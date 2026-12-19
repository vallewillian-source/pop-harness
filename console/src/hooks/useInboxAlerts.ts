import { useCallback, useEffect, useRef } from "react";

export const INBOX_SOUND_STORAGE_KEY = "poph-console.inbox-sound";
export const ALERT_THROTTLE_MS = 10_000;
export const CHIME_DURATION_MS = 200;
export const ALERT_STALE_MS = 60_000;
const CHIME_FREQUENCY_HZ = 880;

export function readInboxSoundEnabled(): boolean {
    try {
        return globalThis.localStorage?.getItem(INBOX_SOUND_STORAGE_KEY) !== "off";
    } catch {
        return true;
    }
}

export function writeInboxSoundEnabled(enabled: boolean): void {
    try {
        globalThis.localStorage?.setItem(INBOX_SOUND_STORAGE_KEY, enabled ? "on" : "off");
    } catch {
        return;
    }
}

type AudioContextConstructor = new () => AudioContext;

function audioContextConstructor(): AudioContextConstructor | null {
    const scope = globalThis as unknown as {
        AudioContext?: AudioContextConstructor;
        webkitAudioContext?: AudioContextConstructor;
    };
    return scope.AudioContext ?? scope.webkitAudioContext ?? null;
}

function playChime(context: AudioContext): void {
    const start = context.currentTime;
    const duration = CHIME_DURATION_MS / 1000;
    const oscillator = context.createOscillator();
    const gain = context.createGain();
    oscillator.type = "sine";
    oscillator.frequency.value = CHIME_FREQUENCY_HZ;
    gain.gain.setValueAtTime(0.0001, start);
    gain.gain.exponentialRampToValueAtTime(0.18, start + 0.01);
    gain.gain.exponentialRampToValueAtTime(0.0001, start + duration);
    oscillator.connect(gain);
    gain.connect(context.destination);
    oscillator.start(start);
    oscillator.stop(start + duration);
}

export function openConversationFromPath(pathname: string): string | null {
    const segments = pathname.split("/").filter(Boolean);
    if (segments[0] !== "orgs" || segments[2] !== "inbox") return null;
    const conversation = segments[3];
    if (conversation === undefined || conversation === "internal") return null;
    try {
        return decodeURIComponent(conversation);
    } catch {
        return conversation;
    }
}

export type InboxChime = {
    unlock: () => void;
    play: (conversationId: string | null | undefined, now?: number) => boolean;
    reset: () => void;
};

export function useInboxChime(): InboxChime {
    const lastChime = useRef(new Map<string, number>());
    const audio = useRef<{ context: AudioContext; unlocked: boolean } | null>(null);

    const unlock = useCallback(() => {
        const current = audio.current;
        if (current !== null) {
            current.unlocked = true;
            if (current.context.state === "suspended") {
                current.context.resume?.().catch(() => undefined);
            }
            return;
        }
        const Constructor = audioContextConstructor();
        if (Constructor === null) return;
        try {
            const context = new Constructor();
            context.resume?.().catch(() => undefined);
            audio.current = { context, unlocked: true };
        } catch {
            audio.current = null;
        }
    }, []);

    useEffect(() => {
        if (typeof window === "undefined") return;
        const onGesture = () => unlock();
        window.addEventListener("pointerdown", onGesture);
        window.addEventListener("keydown", onGesture);
        return () => {
            window.removeEventListener("pointerdown", onGesture);
            window.removeEventListener("keydown", onGesture);
            const current = audio.current;
            audio.current = null;
            if (current === null) return;
            try {
                current.context.close?.().catch(() => undefined);
            } catch {
                return;
            }
        };
    }, [unlock]);

    const play = useCallback(
        (conversationId: string | null | undefined, now: number = Date.now()): boolean => {
            if (!readInboxSoundEnabled()) return false;
            const current = audio.current;
            if (current === null || !current.unlocked) return false;
            const key =
                typeof conversationId === "string" && conversationId !== ""
                    ? conversationId
                    : "global";
            const previous = lastChime.current.get(key);
            if (previous !== undefined && now - previous < ALERT_THROTTLE_MS) return false;
            lastChime.current.set(key, now);
            try {
                playChime(current.context);
                return true;
            } catch {
                return false;
            }
        },
        [],
    );

    const reset = useCallback(() => {
        lastChime.current = new Map();
    }, []);

    return { unlock, play, reset };
}
