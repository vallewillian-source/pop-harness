import { useEffect, useRef, useState } from "react";
import { markConversationRead } from "../../api/inbox";
import { markInternalRead } from "../../api/internalChat";

const TIMED_RETRY_DELAYS = [1500, 3000, 6000];

export type ReadMarkerState = {
    marking: boolean;
    error: boolean;
};

type RunnerOptions = {
    conversationId: string | null;
    targetId: string | null;
    ready: boolean;
    enabled: boolean;
    mark: (conversationId: string, targetId: string) => Promise<unknown>;
    onMarked?: () => void;
};

function useMarkerRunner({
    conversationId,
    targetId,
    ready,
    enabled,
    mark,
    onMarked,
}: RunnerOptions): ReadMarkerState {
    const marked = useRef<string | null>(null);
    const [marking, setMarking] = useState(false);
    const [error, setError] = useState(false);
    const [wake, setWake] = useState(0);
    const onMarkedRef = useRef(onMarked);
    onMarkedRef.current = onMarked;
    const markRef = useRef(mark);
    markRef.current = mark;

    useEffect(() => {
        marked.current = null;
        setError(false);
    }, [conversationId]);

    useEffect(() => {
        const wakeOnFocus = () => setWake((value) => value + 1);
        const wakeOnVisible = () => {
            if (document.visibilityState === "visible") {
                setWake((value) => value + 1);
            }
        };
        window.addEventListener("focus", wakeOnFocus);
        document.addEventListener("visibilitychange", wakeOnVisible);
        return () => {
            window.removeEventListener("focus", wakeOnFocus);
            document.removeEventListener("visibilitychange", wakeOnVisible);
        };
    }, []);

    useEffect(() => {
        if (!enabled || !ready || conversationId === null || targetId === null) return;
        if (document.visibilityState !== "visible") return;
        if (marked.current !== null && targetId <= marked.current) return;
        let cancelled = false;
        let timer: ReturnType<typeof setTimeout> | null = null;
        let attempt = 0;
        const run = () => {
            if (cancelled) return;
            if (document.visibilityState !== "visible") return;
            if (marked.current !== null && targetId <= marked.current) return;
            setMarking(true);
            markRef
                .current(conversationId, targetId)
                .then(() => {
                    if (cancelled) return;
                    marked.current = targetId;
                    setError(false);
                    setMarking(false);
                    onMarkedRef.current?.();
                })
                .catch(() => {
                    if (cancelled) return;
                    setError(true);
                    setMarking(false);
                    if (attempt < TIMED_RETRY_DELAYS.length) {
                        timer = setTimeout(run, TIMED_RETRY_DELAYS[attempt]);
                        attempt += 1;
                    }
                });
        };
        run();
        return () => {
            cancelled = true;
            if (timer !== null) clearTimeout(timer);
        };
    }, [conversationId, targetId, ready, enabled, wake]);

    return { marking, error };
}

export function useReadMarker(options: {
    orgId: string;
    conversationId: string;
    targetId: string | null;
    ready: boolean;
    enabled: boolean;
    onMarked?: () => void;
}): ReadMarkerState {
    return useMarkerRunner({
        conversationId: options.conversationId,
        targetId: options.targetId,
        ready: options.ready,
        enabled: options.enabled,
        mark: (conversationId, targetId) =>
            markConversationRead(options.orgId, conversationId, targetId),
        onMarked: options.onMarked,
    });
}

export function useInternalReadMarker(options: {
    orgId: string;
    conversationId: string | null;
    targetId: string | null;
    ready: boolean;
    enabled: boolean;
    onMarked?: () => void;
}): ReadMarkerState {
    return useMarkerRunner({
        conversationId: options.conversationId,
        targetId: options.targetId,
        ready: options.ready,
        enabled: options.enabled,
        mark: (conversationId, targetId) =>
            markInternalRead(options.orgId, conversationId, targetId),
        onMarked: options.onMarked,
    });
}
