import { useEffect, useRef, useState } from "react";
import type { OrgEventsStatus } from "@console/hooks/useOrgEvents";
import { useOrgEventsContext } from "./OrgEventsProvider";

export const CONNECTION_BAR_SHOW_DELAY_MS = 1200;
export const CONNECTION_BAR_MIN_VISIBLE_MS = 800;
export const CONNECTION_BAR_RETRY_ACTION_MS = 10_000;
export const CONNECTION_BAR_ANIMATION_MS = 180;

export type ConnectionBarPhase = "hidden" | "connecting" | "reconnecting" | "failed";

export type ConnectionBarState = {
    phase: ConnectionBarPhase;
    showAction: boolean;
    reconnect: () => void;
};

type BarState = {
    phase: ConnectionBarPhase;
    showAction: boolean;
};

type Timers = {
    show: ReturnType<typeof setTimeout> | undefined;
    hide: ReturnType<typeof setTimeout> | undefined;
    action: ReturnType<typeof setTimeout> | undefined;
};

function targetPhase(status: OrgEventsStatus): ConnectionBarPhase {
    if (status === "open") return "hidden";
    if (status === "failed") return "failed";
    if (status === "retrying") return "reconnecting";
    return "connecting";
}

export function useConnectionBar(): ConnectionBarState {
    const { orgId, status, reconnect } = useOrgEventsContext();
    const [state, setState] = useState<BarState>({ phase: "hidden", showAction: false });
    const stateRef = useRef<BarState>(state);
    const shownAtRef = useRef<number | null>(null);
    const timersRef = useRef<Timers>({ show: undefined, hide: undefined, action: undefined });

    const clearTimers = () => {
        const timers = timersRef.current;
        if (timers.show !== undefined) clearTimeout(timers.show);
        if (timers.hide !== undefined) clearTimeout(timers.hide);
        if (timers.action !== undefined) clearTimeout(timers.action);
        timersRef.current = { show: undefined, hide: undefined, action: undefined };
    };
    const clearTimersRef = useRef(clearTimers);
    clearTimersRef.current = clearTimers;

    const applyState = (next: BarState) => {
        const previous = stateRef.current;
        if (previous.phase === next.phase && previous.showAction === next.showAction) return;
        stateRef.current = next;
        setState(next);
    };
    const applyStateRef = useRef(applyState);
    applyStateRef.current = applyState;

    useEffect(() => {
        clearTimersRef.current();
        shownAtRef.current = null;
        applyStateRef.current({ phase: "hidden", showAction: false });
        return () => {
            clearTimersRef.current();
        };
    }, [orgId]);

    useEffect(() => {
        const schedule = () => {
            const now = Date.now();
            const target = targetPhase(status);
            clearTimersRef.current();
            const current = stateRef.current.phase;
            const visible = current !== "hidden";

            if (target === "failed") {
                if (shownAtRef.current === null) shownAtRef.current = now;
                applyStateRef.current({ phase: "failed", showAction: false });
                return;
            }

            if (target === "hidden") {
                if (!visible) {
                    shownAtRef.current = null;
                    return;
                }
                const shownAt = shownAtRef.current;
                const elapsed =
                    shownAt === null ? Number.POSITIVE_INFINITY : now - shownAt;
                if (elapsed >= CONNECTION_BAR_MIN_VISIBLE_MS) {
                    shownAtRef.current = null;
                    applyStateRef.current({ phase: "hidden", showAction: false });
                    return;
                }
                timersRef.current.hide = setTimeout(() => {
                    timersRef.current.hide = undefined;
                    shownAtRef.current = null;
                    applyStateRef.current({ phase: "hidden", showAction: false });
                }, CONNECTION_BAR_MIN_VISIBLE_MS - elapsed);
                return;
            }

            if (target === "reconnecting") {
                timersRef.current.action = setTimeout(() => {
                    timersRef.current.action = undefined;
                    if (stateRef.current.phase !== "reconnecting") return;
                    applyStateRef.current({ ...stateRef.current, showAction: true });
                }, CONNECTION_BAR_RETRY_ACTION_MS);
            }

            if (visible) {
                applyStateRef.current({ phase: target, showAction: false });
                return;
            }

            timersRef.current.show = setTimeout(() => {
                timersRef.current.show = undefined;
                shownAtRef.current = Date.now();
                applyStateRef.current({ phase: target, showAction: false });
            }, CONNECTION_BAR_SHOW_DELAY_MS);
        };
        schedule();
        return () => {
            clearTimersRef.current();
        };
    }, [status, orgId]);

    return { phase: state.phase, showAction: state.showAction, reconnect };
}
