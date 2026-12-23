import { useCallback, useEffect, useRef, useState } from "react";
import { AppState } from "react-native";
import { getToken } from "@console/api/client";
import { requestAttachmentBlob } from "@console/hooks/useAttachmentSource";
import { audioSession } from "@console/media/audioSession";
import type { AudioEngine, AudioEngineOptions, AudioEngineStatus } from "./types";

type WebAudioError = {
    code?: number;
    message?: string;
} | null;

type WebAudio = {
    src: string;
    preload: string;
    currentTime: number;
    duration: number;
    paused: boolean;
    ended: boolean;
    error: WebAudioError;
    canPlayType?: (type: string) => string;
    play: () => Promise<void> | void;
    pause: () => void;
    addEventListener: (type: string, listener: () => void) => void;
    removeEventListener: (type: string, listener: () => void) => void;
};

type WebAudioConstructor = new () => WebAudio;

function audioConstructor(): WebAudioConstructor | null {
    const candidate = (globalThis as { Audio?: WebAudioConstructor }).Audio;
    return typeof candidate === "function" ? candidate : null;
}

function normalizedMime(mime: string | null | undefined): string {
    return (mime ?? "").split(";")[0]?.trim().toLowerCase() ?? "";
}

function mimePlayable(mime: string | null | undefined): boolean {
    const type = normalizedMime(mime);
    if (type === "" || !type.startsWith("audio/")) return true;
    const constructorValue = audioConstructor();
    if (constructorValue === null) return true;
    try {
        const probe = new constructorValue();
        if (typeof probe.canPlayType !== "function") return true;
        return probe.canPlayType(type) !== "";
    } catch {
        return true;
    }
}

function unsupportedErrorCode(code: number | undefined): boolean {
    return code === 3 || code === 4;
}

function errorName(error: unknown): string {
    return error instanceof Error ? error.name : "";
}

function appStateSubscription(
    listener: (state: string) => void,
): { remove: () => void } | null {
    const source = AppState as unknown as {
        addEventListener?: (type: string, handler: (state: string) => void) => {
            remove: () => void;
        };
    };
    if (typeof source.addEventListener !== "function") return null;
    return source.addEventListener("change", listener);
}

export function useAudioEngine({
    orgId,
    conversationId,
    attachmentId,
    mime,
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
    const audioRef = useRef<WebAudio | null>(null);
    const urlRef = useRef<string | null>(null);
    const detachRef = useRef<(() => void) | null>(null);
    const generationRef = useRef(0);
    const mountedRef = useRef(true);

    const releaseSession = useCallback((key?: string) => {
        const target = key ?? sessionKeyRef.current;
        if (audioSession.activeId() === target) audioSession.release(target);
    }, []);

    const teardown = useCallback(() => {
        generationRef.current += 1;
        const detach = detachRef.current;
        detachRef.current = null;
        if (detach !== null) detach();
        const audio = audioRef.current;
        audioRef.current = null;
        if (audio !== null) {
            try {
                audio.pause();
            } catch {
                audioRef.current = null;
            }
            try {
                audio.src = "";
            } catch {
                audioRef.current = null;
            }
        }
        const url = urlRef.current;
        urlRef.current = null;
        if (url !== null) {
            try {
                URL.revokeObjectURL(url);
            } catch {
                urlRef.current = null;
            }
        }
    }, []);

    const applyStatus = useCallback((next: AudioEngineStatus) => {
        statusRef.current = next;
        setStatus(next);
    }, []);

    const pause = useCallback(() => {
        const current = statusRef.current;
        if (
            current === "error" ||
            current === "unsupported" ||
            current === "ready" ||
            current === "paused"
        ) {
            return;
        }
        if (current === "playing") {
            const audio = audioRef.current;
            if (audio !== null) {
                try {
                    audio.pause();
                } catch {
                    audioRef.current = null;
                }
            }
            applyStatus("paused");
            releaseSession();
            return;
        }
        generationRef.current += 1;
        const audio = audioRef.current;
        if (audio !== null) {
            try {
                audio.pause();
            } catch {
                audioRef.current = null;
            }
        }
        applyStatus("ready");
        releaseSession();
    }, [applyStatus, releaseSession]);

    const start = useCallback(() => {
        const key = sessionKeyRef.current;
        if (audioSession.activeId() !== key) audioSession.acquire(key);
        teardown();
        const generation = generationRef.current;
        setPositionMs(0);
        if (getToken() === null) {
            applyStatus("error");
            releaseSession(key);
            return;
        }
        if (!mimePlayable(mime)) {
            applyStatus("unsupported");
            releaseSession(key);
            return;
        }
        applyStatus("downloading");
        void (async () => {
            try {
                const blob = await requestAttachmentBlob(orgId, conversationId, attachmentId);
                if (
                    !mountedRef.current ||
                    generationRef.current !== generation ||
                    sessionKeyRef.current !== key ||
                    audioSession.activeId() !== key
                ) {
                    return;
                }
                const constructorValue = audioConstructor();
                if (constructorValue === null) {
                    applyStatus("error");
                    releaseSession(key);
                    return;
                }
                const blobType = normalizedMime(blob.type);
                if (blobType !== "" && !mimePlayable(blobType)) {
                    applyStatus("unsupported");
                    releaseSession(key);
                    return;
                }
                let objectUrl: string | null = null;
                try {
                    objectUrl = URL.createObjectURL(blob);
                } catch {
                    objectUrl = null;
                }
                if (objectUrl === null) {
                    applyStatus("error");
                    releaseSession(key);
                    return;
                }
                urlRef.current = objectUrl;
                const audio = new constructorValue();
                audioRef.current = audio;
                audio.preload = "auto";
                const listeners: Array<[string, () => void]> = [];
                const listen = (event: string, handler: () => void) => {
                    audio.addEventListener(event, handler);
                    listeners.push([event, handler]);
                };
                detachRef.current = () => {
                    for (const [event, handler] of listeners) {
                        try {
                            audio.removeEventListener(event, handler);
                        } catch {
                            continue;
                        }
                    }
                };
                const readDuration = () => {
                    if (
                        typeof audio.duration === "number" &&
                        Number.isFinite(audio.duration) &&
                        audio.duration > 0
                    ) {
                        setDurationMs(Math.round(audio.duration * 1000));
                    }
                };
                listen("loadedmetadata", readDuration);
                listen("durationchange", readDuration);
                listen("playing", () => {
                    if (sessionKeyRef.current === key && audioSession.activeId() === key) {
                        applyStatus("playing");
                    }
                });
                listen("pause", () => {
                    if (audio.ended) return;
                    if (statusRef.current === "playing") {
                        applyStatus("paused");
                        releaseSession(key);
                    }
                });
                listen("ended", () => {
                    setPositionMs(0);
                    applyStatus("ready");
                    releaseSession(key);
                });
                listen("timeupdate", () => {
                    if (typeof audio.currentTime === "number" && Number.isFinite(audio.currentTime)) {
                        setPositionMs(Math.max(0, Math.round(audio.currentTime * 1000)));
                    }
                });
                listen("error", () => {
                    if (generationRef.current !== generation) return;
                    const code = audio.error?.code;
                    applyStatus(unsupportedErrorCode(code) ? "unsupported" : "error");
                    releaseSession(key);
                });
                audio.src = objectUrl;
                applyStatus("loading");
                try {
                    const result = audio.play();
                    if (result !== undefined && typeof result.then === "function") {
                        void result.catch((failure: unknown) => {
                            if (
                                !mountedRef.current ||
                                generationRef.current !== generation ||
                                sessionKeyRef.current !== key
                            ) {
                                return;
                            }
                            const name = errorName(failure);
                            if (name === "AbortError") return;
                            applyStatus(name === "NotSupportedError" ? "unsupported" : "error");
                            releaseSession(key);
                        });
                    }
                } catch {
                    applyStatus("error");
                    releaseSession(key);
                }
            } catch (failure: unknown) {
                if (
                    !mountedRef.current ||
                    generationRef.current !== generation ||
                    sessionKeyRef.current !== key
                ) {
                    return;
                }
                if (errorName(failure) === "AbortError") return;
                applyStatus("error");
                releaseSession(key);
            }
        })();
    }, [
        orgId,
        conversationId,
        attachmentId,
        mime,
        applyStatus,
        releaseSession,
        teardown,
    ]);

    const play = useCallback(() => {
        const current = statusRef.current;
        if (current === "playing" || current === "downloading" || current === "loading") {
            return;
        }
        const key = sessionKeyRef.current;
        const audio = audioRef.current;
        if (current === "paused" && audio !== null) {
            if (audioSession.activeId() !== key) audioSession.acquire(key);
            applyStatus("loading");
            try {
                const result = audio.play();
                if (result !== undefined && typeof result.then === "function") {
                    void result.catch((failure: unknown) => {
                        if (sessionKeyRef.current !== key) return;
                        const name = errorName(failure);
                        if (name === "AbortError") return;
                        applyStatus(name === "NotSupportedError" ? "unsupported" : "error");
                        releaseSession(key);
                    });
                }
            } catch {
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
        const audio = audioRef.current;
        const bounded = Math.max(0, Math.round(nextPositionMs));
        setPositionMs(bounded);
        if (audio === null) return;
        try {
            audio.currentTime = bounded / 1000;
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
            teardown();
            if (audioSession.activeId() === key) audioSession.release(key);
        };
    }, [sessionKey, teardown]);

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
