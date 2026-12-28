import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { TranslationKey } from "../../i18n/catalog";
import type { MascotMoment, MascotState, MascotTopic } from "../../mascot";

export type AssistantActivity = "reading" | "using";

export type AssistantSignals = {
    offline: boolean;
    disabled: boolean;
    streaming: boolean;
    writing: boolean;
    activity: AssistantActivity | null;
    searching: boolean;
    busy: boolean;
    awaitingApproval: boolean;
    typing: boolean;
};

export const TYPING_MS = 2600;
export const WRITING_MS = 1800;
export const ACTIVITY_MS = 1600;

export function mascotStateFor(signals: AssistantSignals): MascotState {
    if (signals.offline) return "offline";
    if (signals.disabled) return "asleep";
    if (signals.busy) return "using";
    if (signals.streaming) {
        if (signals.searching) return "searching";
        if (signals.activity !== null) return signals.activity;
        return signals.writing ? "writing" : "thinking";
    }
    if (signals.typing) return "listening";
    return signals.awaitingApproval ? "approval" : "idle";
}

const TOPIC_BY_ROUTE: Readonly<Record<string, MascotTopic>> = {
    agents: "settings",
    team: "settings",
    company: "settings",
    knowledge: "knowledge",
    channels: "channel",
    flows: "flow",
    operation: "numbers",
};

export function mascotTopicFor(routeId: string): MascotTopic | null {
    return TOPIC_BY_ROUTE[routeId.split(".")[0] ?? ""] ?? null;
}

const LABELS: Partial<Record<MascotState, TranslationKey>> = {
    thinking: "assistant.mascotThinking",
    searching: "assistant.mascotSearching",
    reading: "assistant.mascotReading",
    using: "assistant.mascotUsing",
    writing: "assistant.mascotWriting",
    approval: "assistant.mascotApproval",
    offline: "assistant.mascotOffline",
};

export function mascotLabelFor(state: MascotState): TranslationKey | null {
    return LABELS[state] ?? null;
}

function useOffline(): boolean {
    const [offline, setOffline] = useState(() => navigator.onLine === false);
    useEffect(() => {
        const update = () => setOffline(navigator.onLine === false);
        window.addEventListener("online", update);
        window.addEventListener("offline", update);
        return () => {
            window.removeEventListener("online", update);
            window.removeEventListener("offline", update);
        };
    }, []);
    return offline;
}

function usePulse(span: number): [boolean, () => void, () => void] {
    const [on, setOn] = useState(false);
    const timer = useRef<number | null>(null);
    const last = useRef(0);
    const drop = useCallback(() => {
        if (timer.current !== null) window.clearTimeout(timer.current);
        timer.current = null;
        setOn(false);
    }, []);
    const beat = useCallback(() => {
        last.current = performance.now();
        if (timer.current !== null) return;
        setOn(true);
        const check = () => {
            const left = span - (performance.now() - last.current);
            if (left > 16) {
                timer.current = window.setTimeout(check, left);
                return;
            }
            timer.current = null;
            setOn(false);
        };
        timer.current = window.setTimeout(check, span);
    }, [span]);
    useEffect(
        () => () => {
            if (timer.current !== null) window.clearTimeout(timer.current);
        },
        [],
    );
    return [on, beat, drop];
}

export type AssistantMascotInput = {
    disabled: boolean;
    streaming: boolean;
    busy: boolean;
    awaitingApproval: boolean;
    draft: string;
    routeId: string;
    tool?: string | null;
};

export type AssistantMascot = {
    state: MascotState;
    topic: MascotTopic | null;
    moment: MascotMoment | null;
    wrote: () => void;
    acted: (activity: AssistantActivity) => void;
    react: (state: "done" | "error" | "declined") => void;
};

export function useAssistantMascot(input: AssistantMascotInput): AssistantMascot {
    const { disabled, streaming, busy, awaitingApproval, draft, routeId, tool = null } = input;
    const offline = useOffline();
    const [writing, wrote, wroteEnough] = usePulse(WRITING_MS);
    const [acting, act, settled] = usePulse(ACTIVITY_MS);
    const [typing, typed, sent] = usePulse(TYPING_MS);
    const [activity, setActivity] = useState<AssistantActivity>("reading");
    const [moment, setMoment] = useState<MascotMoment | null>(null);
    const drafted = useRef(draft);

    useEffect(() => {
        if (draft === drafted.current) return;
        drafted.current = draft;
        if (draft === "") sent();
        else typed();
    }, [draft, sent, typed]);

    useEffect(() => {
        if (streaming) return;
        wroteEnough();
        settled();
    }, [settled, streaming, wroteEnough]);

    const acted = useCallback(
        (next: AssistantActivity) => {
            setActivity(next);
            act();
        },
        [act],
    );
    const react = useCallback(
        (state: "done" | "error" | "declined") => setMoment((last) => ({ state, id: (last?.id ?? 0) + 1 })),
        [],
    );
    const state = mascotStateFor({
        offline,
        disabled,
        streaming,
        writing,
        activity: acting ? activity : null,
        searching: tool !== null,
        busy,
        awaitingApproval,
        typing,
    });
    const topic = mascotTopicFor(routeId);
    return useMemo(() => ({ state, topic, moment, wrote, acted, react }), [acted, moment, react, state, topic, wrote]);
}
