import { useCallback, useEffect, useRef, useState } from "react";
import { AppState } from "react-native";
import {
    createAudioPlayer,
    setAudioModeAsync,
    type AudioPlayer,
    type AudioStatus,
} from "expo-audio";
import { getToken } from "@console/api/client";
import { attachmentPath } from "@console/api/conversation";
import { audioSession } from "@console/media/audioSession";
import { platform } from "@console/platform";
import type { AudioEngine, AudioEngineOptions, AudioEngineStatus } from "./types";

type NativeSubscription = {
    remove: () => void;
};

function appStateSubscription(
    listener: (state: string) => void,
): NativeSubscription | null {
    const source = AppState as unknown as {
        addEventListener?: (type: string, handler: (state: string) => void) => NativeSubscription;
    };
    if (typeof source.addEventListener !== "function") return null;
    return source.addEventListener("change", listener);
}

function unsupportedMessage(message: string | null | undefined): boolean {
    const text = (message ?? "").toLowerCase();
    if (text === "") return false;
    return (
        text.includes("unsupported") ||
        text.includes("not supported") ||
        text.includes("format") ||
        text.includes("codec") ||
        text.includes("decoder")
    );
}

export function useAudioEngine({
    orgId,
    conversationId,
    attachmentId,
    durationMs: declaredDurationMs,
}: AudioEngineOptions): AudioEngine {
    const sessionKey = `${orgId}:${conversationId}:${attachmentId}`;
    const [status, setStatus] = useState<AudioEngineStatus>("ready");
    const [positionMs, setPositionMs] = useState(0);
    const [durationMs, setDurationMs] = useState(() =>
        Math.max(0, Math.round(declaredDurationMs ?? 0)),
    );
    const statusRef = useRef<AudioEngineStatus>("ready");
    statusRef.current = status;
    const sessionKeyRef = useRef(sessionKey);
    sessionKeyRef.current = sessionKey;
    const declaredDurationRef = useRef(Math.max(0, Math.round(declaredDurationMs ?? 0)));
    declaredDurationRef.current = Math.max(0, Math.round(declaredDurationMs ?? 0));
    const playerRef = useRef<AudioPlayer | null>(null);
    const subscriptionRef = useRef<NativeSubscription | null>(null);
    const wantPlayRef = useRef(false);
    const wasPlayingRef = useRef(false);

    const applyStatus = useCallback((next: AudioEngineStatus) => {
        statusRef.current = next;
        setStatus(next);
    }, []);

    const releaseSession = useCallback((key?: string) => {
        const target = key ?? sessionKeyRef.current;
        if (audioSession.activeId() === target) audioSession.release(target);
    }, []);

    const disposePlayer = useCallback(() => {
        const subscription = subscriptionRef.current;
        subscriptionRef.current = null;
        if (subscription !== null) {
            try {
                subscription.remove();
            } catch {
                subscriptionRef.current = null;
            }
        }
        const player = playerRef.current;
        playerRef.current = null;
        if (player !== null) {
            try {
                player.pause();
            } catch {
                playerRef.current = null;
            }
            try {
                player.remove();
            } catch {
                playerRef.current = null;
            }
        }
        wantPlayRef.current = false;
        wasPlayingRef.current = false;
    }, []);

    const pause = useCallback(() => {
        const current = statusRef.current;
        if (
            current === "ready" ||
            current === "paused" ||
            current === "error" ||
            current === "unsupported"
        ) {
            return;
        }
        wantPlayRef.current = false;
        wasPlayingRef.current = false;
        const player = playerRef.current;
        if (player !== null) {
            try {
                player.pause();
            } catch {
                playerRef.current = null;
            }
        }
        applyStatus("paused");
        releaseSession();
    }, [applyStatus, releaseSession]);

    const start = useCallback(() => {
        const key = sessionKeyRef.current;
        if (audioSession.activeId() !== key) audioSession.acquire(key);
        disposePlayer();
        setPositionMs(0);
        if (getToken() === null) {
            applyStatus("error");
            releaseSession(key);
            return;
        }
        void setAudioModeAsync({
            allowsRecording: false,
            playsInSilentMode: true,
            shouldPlayInBackground: false,
            interruptionMode: "doNotMix",
        }).catch(() => undefined);
        const token = getToken();
        const uri = `${platform().apiBase}${attachmentPath(orgId, conversationId, attachmentId)}`;
        const source =
            token === null
                ? { uri }
                : { uri, headers: { authorization: `Bearer ${token}` } };
        wantPlayRef.current = true;
        wasPlayingRef.current = false;
        applyStatus("loading");
        try {
            const player = createAudioPlayer(source, { updateInterval: 250 });
            playerRef.current = player;
            subscriptionRef.current = player.addListener(
                "playbackStatusUpdate",
                (update: AudioStatus) => {
                    if (sessionKeyRef.current !== key || playerRef.current !== player) return;
                    if (
                        typeof update.duration === "number" &&
                        Number.isFinite(update.duration) &&
                        update.duration > 0
                    ) {
                        setDurationMs(Math.round(update.duration * 1000));
                    }
                    if (
                        typeof update.currentTime === "number" &&
                        Number.isFinite(update.currentTime)
                    ) {
                        setPositionMs(Math.max(0, Math.round(update.currentTime * 1000)));
                    }
                    if (update.error !== null && update.error !== undefined && update.error !== "") {
                        wantPlayRef.current = false;
                        wasPlayingRef.current = false;
                        applyStatus(unsupportedMessage(update.error) ? "unsupported" : "error");
                        releaseSession(key);
                        return;
                    }
                    if (update.didJustFinish) {
                        wantPlayRef.current = false;
                        wasPlayingRef.current = false;
                        setPositionMs(0);
                        applyStatus("ready");
                        releaseSession(key);
                        return;
                    }
                    if (update.playing) {
                        wasPlayingRef.current = true;
                        applyStatus("playing");
                        return;
                    }
                    if (wantPlayRef.current && !wasPlayingRef.current) {
                        applyStatus("loading");
                        return;
                    }
                    if (wasPlayingRef.current) {
                        wasPlayingRef.current = false;
                        wantPlayRef.current = false;
                        applyStatus("paused");
                        releaseSession(key);
                    }
                },
            );
            player.play();
        } catch {
            applyStatus("error");
            releaseSession(key);
        }
    }, [
        orgId,
        conversationId,
        attachmentId,
        applyStatus,
        disposePlayer,
        releaseSession,
    ]);

    const play = useCallback(() => {
        const current = statusRef.current;
        if (current === "playing" || current === "loading" || current === "downloading") {
            return;
        }
        const key = sessionKeyRef.current;
        const player = playerRef.current;
        if (current === "paused" && player !== null) {
            if (audioSession.activeId() !== key) audioSession.acquire(key);
            wantPlayRef.current = true;
            wasPlayingRef.current = false;
            applyStatus("loading");
            try {
                player.play();
            } catch {
                wantPlayRef.current = false;
                applyStatus("error");
                releaseSession(key);
            }
            return;
        }
        start();
    }, [applyStatus, releaseSession, start]);

    const toggle = useCallback(() => {
        const current = statusRef.current;
        if (current === "playing") pause();
        else if (current === "ready" || current === "paused") play();
    }, [pause, play]);

    const retry = useCallback(() => {
        start();
    }, [start]);

    const seek = useCallback((nextPositionMs: number) => {
        const bounded = Math.max(0, Math.round(nextPositionMs));
        setPositionMs(bounded);
        const player = playerRef.current;
        if (player === null) return;
        try {
            void Promise.resolve(player.seekTo(bounded / 1000)).catch(() => undefined);
        } catch {
            return;
        }
    }, []);

    useEffect(() => {
        setStatus("ready");
        statusRef.current = "ready";
        setPositionMs(0);
        setDurationMs(declaredDurationRef.current);
        const key = sessionKey;
        return () => {
            disposePlayer();
            if (audioSession.activeId() === key) audioSession.release(key);
        };
    }, [sessionKey, disposePlayer]);

    useEffect(() => {
        return audioSession.subscribe((activeId, previousId) => {
            if (previousId !== sessionKeyRef.current || activeId === sessionKeyRef.current) return;
            const current = statusRef.current;
            if (current === "playing" || current === "loading" || current === "downloading") {
                pause();
            }
        });
    }, [sessionKey, pause]);

    useEffect(() => {
        const subscription = appStateSubscription((next) => {
            if (next === "active") return;
            const current = statusRef.current;
            if (current === "playing" || current === "loading" || current === "downloading") {
                pause();
            }
        });
        return () => subscription?.remove();
    }, [pause]);

    return {
        status,
        positionMs,
        durationMs,
        play,
        pause,
        toggle,
        retry,
        seek,
    };
}
