import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { AssistantToolEvent } from "../../api/assistant";
import type { TranslationKey } from "../../i18n/catalog";
import type { Cue, MascotMoment, MascotState, MascotTopic } from "../../mascot";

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
export const TOOL_MS = 2600;
export const TOOL_GAP_MS = 600;
export const TOOL_RUN_MS = 4000;
export const TOOL_LIMIT_MS = 60000;
export const ERASED_MS = 300;
export const LONG_DRAFT = 280;
export const ERASED_DRAFT = 12;
export const SPREE = 6;

export function mascotStateFor(signals: AssistantSignals): MascotState {
    if (signals.offline) return "offline";
    if (signals.disabled) return "asleep";
    if (signals.busy) return "using";
    if (signals.streaming) {
        if (signals.activity !== null) return signals.activity;
        if (signals.writing) return "writing";
        return signals.searching ? "searching" : "thinking";
    }
    if (signals.typing) return "listening";
    return signals.awaitingApproval ? "approval" : "idle";
}

const SEARCHES: ReadonlySet<string> = new Set(["query", "knowledge", "products"]);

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

type ToolSignal = {
    searching: boolean;
    start: (id: string) => void;
    end: (id: string) => void;
    release: () => void;
    clear: () => void;
};

function useToolSignal(): ToolSignal {
    const [searching, setSearching] = useState(false);
    const timer = useRef<number | null>(null);
    const open = useRef<string | null>(null);
    const begun = useRef(0);
    const runs = useRef(0);
    const drop = useCallback(() => {
        if (timer.current !== null) window.clearTimeout(timer.current);
        timer.current = null;
        open.current = null;
        setSearching(false);
    }, []);
    const dropAfter = useCallback(
        (ms: number) => {
            if (timer.current !== null) window.clearTimeout(timer.current);
            timer.current = window.setTimeout(drop, ms);
        },
        [drop],
    );
    const start = useCallback(
        (id: string) => {
            open.current = id;
            begun.current = performance.now();
            runs.current += 1;
            setSearching(true);
            dropAfter(TOOL_LIMIT_MS);
        },
        [dropAfter],
    );
    const end = useCallback(
        (id: string) => {
            if (open.current !== id) return;
            open.current = null;
            const left = TOOL_MS - (performance.now() - begun.current);
            dropAfter(Math.max(left, runs.current > 1 ? TOOL_RUN_MS : TOOL_GAP_MS));
        },
        [dropAfter],
    );
    const release = useCallback(() => {
        if (timer.current !== null && open.current === null) drop();
    }, [drop]);
    const clear = useCallback(() => {
        runs.current = 0;
        drop();
    }, [drop]);
    useEffect(
        () => () => {
            if (timer.current !== null) window.clearTimeout(timer.current);
        },
        [],
    );
    return { searching, start, end, release, clear };
}

export type AssistantMascotInput = {
    disabled: boolean;
    streaming: boolean;
    busy: boolean;
    awaitingApproval: boolean;
    risky?: boolean;
    draft: string;
    routeId: string;
};

export type AssistantMascot = {
    state: MascotState;
    topic: MascotTopic | null;
    moment: MascotMoment | null;
    cues: readonly Cue[];
    wrote: () => void;
    tool: (event: AssistantToolEvent) => void;
    clearTools: () => void;
    acted: (activity: AssistantActivity) => void;
    react: (state: "done" | "error" | "declined", applied?: number) => void;
};

export function useAssistantMascot(input: AssistantMascotInput): AssistantMascot {
    const { disabled, streaming, busy, awaitingApproval, risky = false, draft, routeId } = input;
    const offline = useOffline();
    const [writing, write, wroteEnough] = usePulse(WRITING_MS);
    const [acting, act, settled] = usePulse(ACTIVITY_MS);
    const [typing, typed, sent] = usePulse(TYPING_MS);
    const { searching, start: startTool, end: endTool, release: releaseTool, clear: clearTools } = useToolSignal();
    const [activity, setActivity] = useState<AssistantActivity>("reading");
    const [moment, setMoment] = useState<MascotMoment | null>(null);
    const drafted = useRef(draft);
    const sending = useRef(streaming || busy);
    const applied = useRef(0);
    const wasOffline = useRef(offline);

    const show = useCallback(
        (state: MascotState, cue?: Cue) => setMoment((last) => ({ state, id: (last?.id ?? 0) + 1, cue })),
        [],
    );

    useEffect(() => {
        sending.current = streaming || busy;
    }, [busy, streaming]);

    useEffect(() => {
        if (draft === drafted.current) return;
        const erased = draft === "" && drafted.current.trim().length >= ERASED_DRAFT;
        drafted.current = draft;
        if (draft !== "") {
            typed();
            return;
        }
        sent();
        if (!erased) return;
        const timer = window.setTimeout(() => {
            if (!sending.current) show("erased");
        }, ERASED_MS);
        return () => window.clearTimeout(timer);
    }, [draft, sent, show, typed]);

    useEffect(() => {
        if (wasOffline.current && !offline) show("online");
        if (offline) clearTools();
        wasOffline.current = offline;
    }, [clearTools, offline, show]);

    useEffect(() => {
        if (streaming) return;
        wroteEnough();
        settled();
        clearTools();
    }, [clearTools, settled, streaming, wroteEnough]);

    const wrote = useCallback(() => {
        releaseTool();
        write();
    }, [releaseTool, write]);
    const tool = useCallback(
        (event: AssistantToolEvent) => {
            if (event.type === "tool.end") {
                endTool(event.id);
                return;
            }
            if (!SEARCHES.has(event.tool)) return;
            wroteEnough();
            settled();
            startTool(event.id);
        },
        [endTool, settled, startTool, wroteEnough],
    );

    const acted = useCallback(
        (next: AssistantActivity) => {
            releaseTool();
            setActivity(next);
            act();
        },
        [act, releaseTool],
    );
    const react = useCallback(
        (state: "done" | "error" | "declined", count = 0) => {
            releaseTool();
            applied.current += count;
            const spree = applied.current >= SPREE;
            if (spree) applied.current = 0;
            show(state, spree ? "spree" : undefined);
        },
        [releaseTool, show],
    );
    const state = mascotStateFor({
        offline,
        disabled,
        streaming,
        writing,
        activity: acting ? activity : null,
        searching,
        busy,
        awaitingApproval,
        typing,
    });
    const topic = mascotTopicFor(routeId);
    const long = draft.length >= LONG_DRAFT;
    const cues = useMemo<readonly Cue[]>(() => [...(long ? (["long"] as const) : []), ...(risky ? (["risk"] as const) : [])], [long, risky]);
    return useMemo(
        () => ({ state, topic, moment, cues, wrote, tool, clearTools, acted, react }),
        [acted, clearTools, cues, moment, react, state, tool, topic, wrote],
    );
}
