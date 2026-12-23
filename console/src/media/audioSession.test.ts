import { describe, expect, it, vi } from "vitest";
import { createAudioSession } from "./audioSession";

describe("audio session", () => {
    it("keeps a single active audio and notifies the previous one", () => {
        const session = createAudioSession();
        const seen: Array<[string | null, string | null]> = [];
        session.subscribe((activeId, previousId) => {
            seen.push([activeId, previousId]);
        });

        session.acquire("audio_a");
        expect(session.activeId()).toBe("audio_a");

        session.acquire("audio_b");
        expect(session.activeId()).toBe("audio_b");
        expect(seen).toEqual([
            ["audio_a", null],
            ["audio_b", "audio_a"],
        ]);
    });

    it("does not notify again when the same audio acquires twice", () => {
        const session = createAudioSession();
        const listener = vi.fn();
        session.subscribe(listener);

        session.acquire("audio_a");
        session.acquire("audio_a");
        expect(listener).toHaveBeenCalledTimes(1);
    });

    it("releases only the active audio and stops all on demand", () => {
        const session = createAudioSession();
        session.acquire("audio_a");
        session.release("audio_b");
        expect(session.activeId()).toBe("audio_a");

        session.stopAll();
        expect(session.activeId()).toBeNull();

        session.acquire("audio_b");
        session.release("audio_b");
        expect(session.activeId()).toBeNull();
    });

    it("stops notifying after unsubscribe and survives a throwing listener", () => {
        const session = createAudioSession();
        const listener = vi.fn();
        const leave = session.subscribe(listener);
        session.subscribe(() => {
            throw new Error("broken player");
        });

        session.acquire("audio_a");
        leave();
        session.acquire("audio_b");
        expect(listener).toHaveBeenCalledTimes(1);
        expect(session.activeId()).toBe("audio_b");
    });

    it("ignores an empty identifier", () => {
        const session = createAudioSession();
        session.acquire("");
        expect(session.activeId()).toBeNull();
    });
});
