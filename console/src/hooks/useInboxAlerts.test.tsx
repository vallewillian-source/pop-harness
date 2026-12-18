import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { OrgEvent } from "../api/events";
import { FakeServer } from "../testing/server";
import {
    ALERT_STALE_MS,
    ALERT_THROTTLE_MS,
    CHIME_DURATION_MS,
    INBOX_SOUND_STORAGE_KEY,
    openConversationFromPath,
    useInboxAlerts,
} from "./useInboxAlerts";

const ORG = "org_1";
const ACTOR = "usr_ana";
const ACTOR_ID = "user:usr_ana";

type AlertProps = {
    events: OrgEvent[];
    open: string | null;
};

function conversationItem(
    id: string,
    overrides: Record<string, unknown> = {},
): Record<string, unknown> {
    return {
        id,
        org_id: ORG,
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        client_name: id,
        summary: null,
        target_department_id: null,
        assignee_id: ACTOR_ID,
        version: 1,
        created_at: 1,
        updated_at: 1,
        last_message_at: 1,
        unread: 1,
        ...overrides,
    };
}

function installList(items: Record<string, unknown>[]) {
    return new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations`, {
            status: 200,
            body: { items, next_cursor: null },
        })
        .install();
}

function messageEvent(
    id: number,
    conversationId: string,
    overrides: Record<string, unknown> = {},
): OrgEvent {
    return {
        id,
        kind: "message.created",
        conversationId,
        data: {
            conversation_id: conversationId,
            message_id: `msg_${id}`,
            direction: "in",
            role: "user",
            origin: "customer",
            author_id: "user:customer",
            ...overrides,
        },
    };
}

function updatedEvent(
    id: number,
    conversationId: string,
    status: string,
    assigneeId: string | null,
): OrgEvent {
    return {
        id,
        kind: "conversation.updated",
        conversationId,
        data: {
            conversation_id: conversationId,
            status,
            assignee_id: assigneeId,
            target_department_id: null,
        },
    };
}

function installAudio() {
    const starts: number[] = [];
    const stops: number[] = [];
    const oscillators: {
        start: ReturnType<typeof vi.fn>;
        stop: ReturnType<typeof vi.fn>;
        frequency: { value: number };
    }[] = [];
    const context = {
        currentTime: 0,
        destination: {},
        state: "running",
        createOscillator: () => {
            const oscillator = {
                type: "sine",
                frequency: { value: 0 },
                connect: vi.fn(),
                start: vi.fn((when: number) => {
                    starts.push(when);
                }),
                stop: vi.fn((when: number) => {
                    stops.push(when);
                }),
            };
            oscillators.push(oscillator);
            return oscillator;
        },
        createGain: () => ({
            gain: {
                setValueAtTime: vi.fn(),
                exponentialRampToValueAtTime: vi.fn(),
            },
            connect: vi.fn(),
        }),
        resume: vi.fn(async () => undefined),
        close: vi.fn(async () => undefined),
    };
    const Stub = vi.fn(function StubAudioContext() {
        return context;
    });
    vi.stubGlobal("AudioContext", Stub);
    return { starts, stops, oscillators, context, Stub };
}

function mountAlerts(initial: AlertProps, actorId: string | null = ACTOR) {
    return renderHook(
        (props: AlertProps) =>
            useInboxAlerts(ORG, actorId, {
                events: props.events,
                openConversationId: props.open,
            }),
        { initialProps: initial },
    );
}

async function flushMicrotasks(): Promise<void> {
    await act(async () => {
        for (let index = 0; index < 16; index += 1) await Promise.resolve();
    });
}

function unlockAudio(): void {
    act(() => {
        window.dispatchEvent(new Event("pointerdown"));
    });
}

function setDocumentHidden(hidden: boolean): void {
    Object.defineProperty(document, "hidden", { configurable: true, get: () => hidden });
}

beforeEach(() => {
    vi.useFakeTimers();
    window.localStorage.clear();
    window.sessionStorage.clear();
    delete (document as { hidden?: unknown }).hidden;
});

afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    delete (document as { hidden?: unknown }).hidden;
    window.localStorage.clear();
    window.sessionStorage.clear();
});

describe("openConversationFromPath", () => {
    it.each([
        ["/orgs/o1/inbox", null],
        ["/orgs/o1/inbox/c1", "c1"],
        ["/orgs/o1/inbox/c%201", "c 1"],
        ["/orgs/o1/inbox/internal", null],
        ["/orgs/o1/inbox/internal/c1", null],
        ["/orgs/o1/channels", null],
        ["/orgs/o1/agents/a1", null],
    ])("%s → %s", (path, expected) => {
        expect(openConversationFromPath(path)).toBe(expected);
    });
});

describe("useInboxAlerts", () => {
    it("plays a 200 ms chime for an inbound message of my open conversation on the inbox list", async () => {
        installList([conversationItem("c1")]);
        const audio = installAudio();
        const { rerender } = mountAlerts({ events: [], open: null });
        await flushMicrotasks();
        unlockAudio();

        rerender({ events: [messageEvent(1, "c1")], open: null });

        expect(audio.oscillators).toHaveLength(1);
        expect(audio.starts).toEqual([0]);
        expect(audio.stops).toEqual([CHIME_DURATION_MS / 1000]);
        expect(audio.oscillators[0]?.frequency.value).toBe(880);
    });

    it("stays silent when the same conversation is open and the tab is visible", async () => {
        installList([conversationItem("c1")]);
        const audio = installAudio();
        const { rerender } = mountAlerts({ events: [], open: "c1" });
        await flushMicrotasks();
        unlockAudio();

        rerender({ events: [messageEvent(1, "c1")], open: "c1" });

        expect(audio.oscillators).toHaveLength(0);

        setDocumentHidden(true);
        rerender({ events: [messageEvent(1, "c1"), messageEvent(2, "c1")], open: "c1" });

        expect(audio.oscillators).toHaveLength(1);
    });

    it("chimes when another conversation is open and the tab is visible", async () => {
        installList([conversationItem("c1"), conversationItem("c2")]);
        const audio = installAudio();
        const { rerender } = mountAlerts({ events: [], open: "c2" });
        await flushMicrotasks();
        unlockAudio();

        rerender({ events: [messageEvent(1, "c1")], open: "c2" });

        expect(audio.oscillators).toHaveLength(1);
    });

    it("ignores outbound messages and the actor's own messages", async () => {
        installList([conversationItem("c1")]);
        const audio = installAudio();
        const { rerender } = mountAlerts({ events: [], open: null });
        await flushMicrotasks();
        unlockAudio();

        rerender({
            events: [
                messageEvent(1, "c1", { direction: "out" }),
                messageEvent(2, "c1", { author_id: ACTOR_ID }),
                messageEvent(3, "c1", { author_id: ACTOR }),
            ],
            open: null,
        });

        expect(audio.oscillators).toHaveLength(0);
    });

    it("ignores conversations assigned to another actor, closed conversations and unknown conversations", async () => {
        installList([
            conversationItem("c1"),
            conversationItem("c_other", { assignee_id: "user:other" }),
            conversationItem("c_closed", { status: "closed" }),
        ]);
        const audio = installAudio();
        const { rerender } = mountAlerts({ events: [], open: null });
        await flushMicrotasks();
        unlockAudio();

        rerender({
            events: [
                messageEvent(1, "c_other"),
                messageEvent(2, "c_closed"),
                messageEvent(3, "c_unknown"),
            ],
            open: null,
        });

        expect(audio.oscillators).toHaveLength(0);
    });

    it("follows assignment and status updates from conversation.updated events", async () => {
        installList([conversationItem("c_other", { assignee_id: "user:other" })]);
        const audio = installAudio();
        const { rerender } = mountAlerts({ events: [], open: null });
        await flushMicrotasks();
        unlockAudio();

        rerender({ events: [messageEvent(1, "c_other")], open: null });
        expect(audio.oscillators).toHaveLength(0);

        const assigned: OrgEvent[] = [
            messageEvent(1, "c_other"),
            updatedEvent(2, "c_other", "transferred", ACTOR_ID),
        ];
        rerender({ events: assigned, open: null });
        await flushMicrotasks();
        rerender({
            events: [...assigned, messageEvent(3, "c_other")],
            open: null,
        });
        expect(audio.oscillators).toHaveLength(1);

        act(() => {
            vi.advanceTimersByTime(ALERT_THROTTLE_MS);
        });
        const closed: OrgEvent[] = [
            ...assigned,
            messageEvent(3, "c_other"),
            updatedEvent(4, "c_other", "closed", ACTOR_ID),
        ];
        rerender({ events: closed, open: null });
        rerender({ events: [...closed, messageEvent(5, "c_other")], open: null });
        expect(audio.oscillators).toHaveLength(1);
    });

    it("chimes for a new conversation whose assignment update arrives after the message in the same batch", async () => {
        installList([]);
        const audio = installAudio();
        const { rerender } = mountAlerts({ events: [], open: null });
        await flushMicrotasks();
        unlockAudio();

        rerender({
            events: [
                messageEvent(1, "c_new"),
                updatedEvent(2, "c_new", "transferred", ACTOR_ID),
            ],
            open: null,
        });

        expect(audio.oscillators).toHaveLength(1);
    });

    it("throttles to one chime per conversation per ten seconds", async () => {
        installList([conversationItem("c1"), conversationItem("c2")]);
        const audio = installAudio();
        const { rerender } = mountAlerts({ events: [], open: null });
        await flushMicrotasks();
        unlockAudio();

        rerender({ events: [messageEvent(1, "c1")], open: null });
        expect(audio.oscillators).toHaveLength(1);

        rerender({ events: [messageEvent(1, "c1"), messageEvent(2, "c1")], open: null });
        expect(audio.oscillators).toHaveLength(1);

        rerender({
            events: [messageEvent(1, "c1"), messageEvent(2, "c1"), messageEvent(3, "c2")],
            open: null,
        });
        expect(audio.oscillators).toHaveLength(2);

        act(() => {
            vi.advanceTimersByTime(ALERT_THROTTLE_MS - 1);
        });
        rerender({
            events: [
                messageEvent(1, "c1"),
                messageEvent(2, "c1"),
                messageEvent(3, "c2"),
                messageEvent(4, "c1"),
            ],
            open: null,
        });
        expect(audio.oscillators).toHaveLength(2);

        act(() => {
            vi.advanceTimersByTime(1);
        });
        rerender({
            events: [
                messageEvent(1, "c1"),
                messageEvent(2, "c1"),
                messageEvent(3, "c2"),
                messageEvent(4, "c1"),
                messageEvent(5, "c1"),
            ],
            open: null,
        });
        expect(audio.oscillators).toHaveLength(3);
    });

    it("stays silent while sound is off and chimes again when it is back on", async () => {
        window.localStorage.setItem(INBOX_SOUND_STORAGE_KEY, "off");
        installList([conversationItem("c1"), conversationItem("c2")]);
        const audio = installAudio();
        const { rerender } = mountAlerts({ events: [], open: null });
        await flushMicrotasks();
        unlockAudio();

        rerender({ events: [messageEvent(1, "c1")], open: null });
        expect(audio.oscillators).toHaveLength(0);

        window.localStorage.setItem(INBOX_SOUND_STORAGE_KEY, "on");
        rerender({ events: [messageEvent(1, "c1"), messageEvent(2, "c2")], open: null });
        expect(audio.oscillators).toHaveLength(1);
    });

    it("stays silent before the first user gesture unlocks audio", async () => {
        installList([conversationItem("c1"), conversationItem("c2")]);
        const audio = installAudio();
        const { rerender } = mountAlerts({ events: [], open: null });
        await flushMicrotasks();

        rerender({ events: [messageEvent(1, "c1")], open: null });
        expect(audio.oscillators).toHaveLength(0);

        act(() => {
            window.dispatchEvent(new Event("keydown"));
        });
        rerender({ events: [messageEvent(1, "c1"), messageEvent(2, "c2")], open: null });
        expect(audio.oscillators).toHaveLength(1);
    });

    it("never throws and stays silent when AudioContext is unavailable", async () => {
        vi.stubGlobal("AudioContext", undefined);
        installList([conversationItem("c1")]);
        const { rerender } = mountAlerts({ events: [], open: null });
        await flushMicrotasks();
        unlockAudio();

        expect(() => rerender({ events: [messageEvent(1, "c1")], open: null })).not.toThrow();
    });

    it("ignores stale replayed events from the event feed", async () => {
        installList([conversationItem("c1")]);
        const audio = installAudio();
        const { rerender } = mountAlerts({ events: [], open: null });
        await flushMicrotasks();
        unlockAudio();
        const now = Date.now();

        rerender({
            events: [messageEvent(1, "c1", { created_at: now - ALERT_STALE_MS - 1000 })],
            open: null,
        });
        expect(audio.oscillators).toHaveLength(0);

        rerender({
            events: [
                messageEvent(1, "c1", { created_at: now - ALERT_STALE_MS - 1000 }),
                messageEvent(2, "c1", { created_at: now }),
            ],
            open: null,
        });
        expect(audio.oscillators).toHaveLength(1);
    });

    it("does not chime while the actor id is unknown", async () => {
        installList([conversationItem("c1")]);
        const audio = installAudio();
        const { rerender } = mountAlerts({ events: [], open: null }, null);
        await flushMicrotasks();
        unlockAudio();

        rerender({ events: [messageEvent(1, "c1")], open: null });

        expect(audio.oscillators).toHaveLength(0);
    });
});
