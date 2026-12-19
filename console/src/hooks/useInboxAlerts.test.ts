import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
    ALERT_THROTTLE_MS,
    CHIME_DURATION_MS,
    INBOX_SOUND_STORAGE_KEY,
    openConversationFromPath,
    readInboxSoundEnabled,
    useInboxChime,
    writeInboxSoundEnabled,
} from "./useInboxAlerts";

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

function unlockAudio(): void {
    act(() => {
        window.dispatchEvent(new Event("pointerdown"));
    });
}

beforeEach(() => {
    window.localStorage.clear();
});

afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    window.localStorage.clear();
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

describe("sound preference", () => {
    it("defaults to sound on and persists the off state", () => {
        expect(readInboxSoundEnabled()).toBe(true);
        writeInboxSoundEnabled(false);
        expect(window.localStorage.getItem(INBOX_SOUND_STORAGE_KEY)).toBe("off");
        expect(readInboxSoundEnabled()).toBe(false);
        writeInboxSoundEnabled(true);
        expect(readInboxSoundEnabled()).toBe(true);
    });
});

describe("useInboxChime", () => {
    it("plays a 200 ms 880 Hz chime after the first user gesture unlocks audio", () => {
        const audio = installAudio();
        const { result } = renderHook(() => useInboxChime());

        expect(result.current.play("c1")).toBe(false);
        unlockAudio();
        expect(result.current.play("c1")).toBe(true);
        expect(audio.oscillators).toHaveLength(1);
        expect(audio.starts).toEqual([0]);
        expect(audio.stops).toEqual([CHIME_DURATION_MS / 1000]);
        expect(audio.oscillators[0]?.frequency.value).toBe(880);
    });

    it("unlocks audio on a key gesture as well", () => {
        const audio = installAudio();
        const { result } = renderHook(() => useInboxChime());

        act(() => {
            window.dispatchEvent(new Event("keydown"));
        });
        expect(result.current.play("c1")).toBe(true);
        expect(audio.oscillators).toHaveLength(1);
    });

    it("stays silent while sound is off and chimes again when it is back on", () => {
        writeInboxSoundEnabled(false);
        const audio = installAudio();
        const { result } = renderHook(() => useInboxChime());
        unlockAudio();

        expect(result.current.play("c1")).toBe(false);
        expect(audio.oscillators).toHaveLength(0);

        writeInboxSoundEnabled(true);
        expect(result.current.play("c1")).toBe(true);
        expect(audio.oscillators).toHaveLength(1);
    });

    it("throttles to one chime per conversation per ten seconds", () => {
        const audio = installAudio();
        const { result } = renderHook(() => useInboxChime());
        unlockAudio();
        const base = Date.now();

        expect(result.current.play("c1", base)).toBe(true);
        expect(result.current.play("c1", base)).toBe(false);
        expect(result.current.play("c2", base)).toBe(true);
        expect(result.current.play("c1", base + ALERT_THROTTLE_MS - 1)).toBe(false);
        expect(result.current.play("c1", base + ALERT_THROTTLE_MS)).toBe(true);
        expect(audio.oscillators).toHaveLength(3);
    });

    it("resets the throttle per conversation", () => {
        installAudio();
        const { result } = renderHook(() => useInboxChime());
        unlockAudio();
        const base = Date.now();

        expect(result.current.play("c1", base)).toBe(true);
        expect(result.current.play("c1", base + 1)).toBe(false);
        act(() => result.current.reset());
        expect(result.current.play("c1", base + 2)).toBe(true);
    });

    it("never throws and stays silent when AudioContext is unavailable", () => {
        vi.stubGlobal("AudioContext", undefined);
        const { result } = renderHook(() => useInboxChime());
        unlockAudio();
        expect(result.current.play("c1")).toBe(false);
    });

    it("closes the audio context on unmount", () => {
        const audio = installAudio();
        const view = renderHook(() => useInboxChime());
        unlockAudio();
        view.unmount();
        expect(audio.context.close).toHaveBeenCalledOnce();
    });
});
