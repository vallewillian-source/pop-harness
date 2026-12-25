import { useEffect, useRef, useState } from "react";
import {
    normalizeAvatarVersion,
    peekAvatarSource,
    requestAvatarSource,
    subscribeAvatarCache,
    type AvatarKind,
    type AvatarSource,
} from "../api/avatars";

export type UseAvatarSourceOptions = {
    orgId: string;
    conversationId?: string;
    contactId?: string;
    kind?: AvatarKind;
    version: string | null | undefined;
};

export function useAvatarSource({
    orgId,
    conversationId,
    contactId,
    kind = "contact",
    version,
}: UseAvatarSourceOptions): string | null {
    const normalizedVersion = normalizeAvatarVersion(version);
    const request = { orgId, conversationId, contactId, kind, version: normalizedVersion };
    const [source, setSource] = useState<string | null>(() => {
        if (normalizedVersion === null) return null;
        return peekAvatarSource(request)?.url ?? null;
    });
    const sourceRef = useRef(source);
    sourceRef.current = source;
    const timerRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

    useEffect(() => {
        return subscribeAvatarCache((event) => {
            if (event.type === "clear") {
                if (timerRef.current !== undefined) {
                    globalThis.clearTimeout(timerRef.current);
                    timerRef.current = undefined;
                }
                setSource(null);
                return;
            }
            if (event.url === sourceRef.current) {
                if (timerRef.current !== undefined) {
                    globalThis.clearTimeout(timerRef.current);
                    timerRef.current = undefined;
                }
                setSource(null);
            }
        });
    }, []);

    useEffect(() => {
        const clearTimer = () => {
            if (timerRef.current !== undefined) {
                globalThis.clearTimeout(timerRef.current);
                timerRef.current = undefined;
            }
        };
        if (normalizedVersion === null) {
            clearTimer();
            setSource(null);
            return;
        }
        let active = true;
        const request = { orgId, conversationId, contactId, kind, version: normalizedVersion };
        const apply = (next: AvatarSource | null) => {
            if (!active) return;
            clearTimer();
            setSource(next?.url ?? null);
            if (next === null) return;
            const delay = next.expiresAt - Date.now();
            if (!Number.isFinite(delay) || delay <= 0) return;
            timerRef.current = globalThis.setTimeout(() => {
                if (!active) return;
                timerRef.current = undefined;
                setSource((current) => (current === next.url ? null : current));
                void requestAvatarSource(request).then(apply);
            }, delay);
        };
        const cached = peekAvatarSource(request);
        if (cached !== null) {
            apply(cached);
        } else {
            setSource(null);
            void requestAvatarSource(request).then(apply);
        }
        return () => {
            active = false;
            clearTimer();
        };
    }, [orgId, conversationId, contactId, kind, normalizedVersion]);

    return source;
}
