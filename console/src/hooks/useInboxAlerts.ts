import { useCallback, useEffect, useRef } from "react";
import {
    ORG_EVENT_ASSIGNMENT_CHANGED,
    ORG_EVENT_CONVERSATION_UPDATED,
    ORG_EVENT_MESSAGE_CREATED,
    type OrgEvent,
} from "../api/events";
import { listConversations } from "../api/inbox";
import { sameActor } from "../components/inbox/inboxData";

export const INBOX_SOUND_STORAGE_KEY = "poph-console.inbox-sound";
export const ALERT_THROTTLE_MS = 10_000;
export const CHIME_DURATION_MS = 200;
export const ALERT_STALE_MS = 60_000;
const CHIME_FREQUENCY_HZ = 880;
const ASSIGNED_LIMIT = 200;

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

type ConversationAlertState = {
    assigneeId: string | null;
    status: string;
};

export type UseInboxAlertsOptions = {
    events: readonly OrgEvent[];
    openConversationId?: string | null;
};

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

function textField(event: OrgEvent, key: string): string | null {
    const value = event.data[key];
    return typeof value === "string" && value !== "" ? value : null;
}

function conversationIdOf(event: OrgEvent): string | null {
    return event.conversationId ?? textField(event, "conversation_id");
}

function isStateEvent(event: OrgEvent): boolean {
    return (
        event.kind === ORG_EVENT_CONVERSATION_UPDATED ||
        event.kind === ORG_EVENT_ASSIGNMENT_CHANGED
    );
}

function applyStateEvent(map: Map<string, ConversationAlertState>, event: OrgEvent): void {
    if (!isStateEvent(event)) return;
    const conversationId = conversationIdOf(event);
    if (conversationId === null) return;
    const current = map.get(conversationId);
    const status = textField(event, "status");
    const rawAssignee = event.data["assignee_id"];
    let assigneeId = current?.assigneeId ?? null;
    if (rawAssignee === null) {
        assigneeId = null;
    } else if (typeof rawAssignee === "string" && rawAssignee !== "") {
        assigneeId = rawAssignee;
    }
    map.set(conversationId, {
        assigneeId,
        status: status ?? current?.status ?? "open",
    });
}

function isStale(event: OrgEvent, now: number): boolean {
    const createdAt = event.data["created_at"];
    if (typeof createdAt !== "number" || !Number.isFinite(createdAt) || createdAt <= 0) {
        return false;
    }
    return now - createdAt > ALERT_STALE_MS;
}

export function useInboxAlerts(
    orgId: string | null | undefined,
    actorId: string | null,
    options: UseInboxAlertsOptions,
): void {
    const conversations = useRef(new Map<string, ConversationAlertState>());
    const tracker = useRef<{ org: string | null; ids: Set<number> }>({
        org: null,
        ids: new Set(),
    });
    const lastChime = useRef(new Map<string, number>());
    const audio = useRef<{ context: AudioContext; unlocked: boolean } | null>(null);
    const events = options.events;
    const openConversationId = options.openConversationId ?? null;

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

    useEffect(() => {
        if (orgId === null || orgId === undefined || orgId === "") {
            conversations.current = new Map();
            return;
        }
        const chosenActor = actorId;
        let cancelled = false;
        listConversations(orgId, { assignee: "me", limit: ASSIGNED_LIMIT })
            .then((page) => {
                if (cancelled) return;
                for (const item of page.items) {
                    const current = conversations.current.get(item.id);
                    const listedAssignee =
                        item.assignee_id ?? item.assignee?.id ?? chosenActor ?? null;
                    conversations.current.set(item.id, {
                        assigneeId: current?.assigneeId ?? listedAssignee,
                        status: current?.status ?? item.status,
                    });
                }
            })
            .catch(() => undefined);
        return () => {
            cancelled = true;
        };
    }, [orgId, actorId]);

    useEffect(() => {
        if (orgId === null || orgId === undefined || orgId === "") return;
        const currentTracker = tracker.current;
        if (currentTracker.org !== orgId) {
            conversations.current = new Map();
            lastChime.current = new Map();
            tracker.current = {
                org: orgId,
                ids: new Set(events.map((event) => event.id)),
            };
            return;
        }
        const fresh = events.filter((event) => !currentTracker.ids.has(event.id));
        if (fresh.length === 0) return;
        for (const event of fresh) currentTracker.ids.add(event.id);
        const audioState = audio.current;
        const visible = typeof document !== "undefined" ? !document.hidden : true;
        const now = Date.now();
        for (let index = 0; index < fresh.length; index += 1) {
            const event = fresh[index];
            if (event === undefined) continue;
            if (isStateEvent(event)) {
                applyStateEvent(conversations.current, event);
                continue;
            }
            if (event.kind !== ORG_EVENT_MESSAGE_CREATED) continue;
            if (event.data["direction"] !== "in") continue;
            if (isStale(event, now)) continue;
            const author = textField(event, "author_id");
            if (author !== null && actorId !== null && sameActor(author, actorId)) continue;
            const conversationId = conversationIdOf(event);
            if (conversationId === null) continue;
            let state = conversations.current.get(conversationId);
            if (state === undefined) {
                const upcoming = fresh
                    .slice(index + 1)
                    .find(
                        (candidate) =>
                            isStateEvent(candidate) &&
                            conversationIdOf(candidate) === conversationId,
                    );
                if (upcoming === undefined) continue;
                applyStateEvent(conversations.current, upcoming);
                state = conversations.current.get(conversationId);
            }
            if (state === undefined || state.status === "closed") continue;
            if (actorId === null || state.assigneeId === null) continue;
            if (!sameActor(state.assigneeId, actorId)) continue;
            if (!readInboxSoundEnabled()) continue;
            if (audioState === null || !audioState.unlocked) continue;
            if (visible && openConversationId === conversationId) continue;
            const previous = lastChime.current.get(conversationId);
            if (previous !== undefined && now - previous < ALERT_THROTTLE_MS) continue;
            lastChime.current.set(conversationId, now);
            try {
                playChime(audioState.context);
            } catch {
                continue;
            }
        }
    }, [orgId, actorId, events, openConversationId]);
}
