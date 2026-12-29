import { describe, expect, it } from "vitest";
import { STATES, defineClip, type Clip, type Cue, type MascotState } from "./clip";
import { ACT_GAP_MS, Director, MIN_SWAP_MS, MOMENTS, PATIENCE_MS, SECOND_CALL_MS, SLEEP_AFTER_MS, type Stage } from "./director";
import { createSeenStore, type SeenStore } from "./seen";
import { memoryStorage, seeded } from "./testing";

const make = (id: string, state: MascotState, extra: Partial<Parameters<typeof defineClip>[0]> = {}): Clip =>
    defineClip({ id, state, weight: "common", duration: 3000, ...extra });

const CLIPS: Clip[] = [
    make("idle.base", "idle", { role: "base", loop: [0, 3000] }),
    make("idle.a", "idle"),
    make("idle.b", "idle"),
    ...STATES.filter((state) => state !== "idle").flatMap((state) => [
        make(`${state}.a`, state, MOMENTS.has(state) || state === "asleep" ? {} : { loop: [500, 2500] }),
        make(`${state}.b`, state, MOMENTS.has(state) || state === "asleep" ? {} : { loop: [500, 2500] }),
    ]),
];

function setup(options: { seed?: number; clips?: Clip[]; seen?: SeenStore; cues?: () => Cue[] } = {}) {
    const clips = options.clips ?? CLIPS;
    const swaps: { id: string; at: number }[] = [];
    let time = 0;
    let finishing = false;
    const stage: Stage & { clip: Clip | null; time: number } = {
        clip: null,
        time: 0,
        get ended() {
            return this.clip !== null && this.time >= this.clip.duration;
        },
        get looping() {
            return this.clip?.loop != null && !finishing;
        },
        play(clip) {
            this.clip = clip;
            this.time = 0;
            finishing = false;
        },
        finish() {
            finishing = true;
        },
    };
    const director = new Director({
        stage,
        clips: (state) => clips.filter((clip) => clip.state === state),
        seen: options.seen ?? createSeenStore({ storage: memoryStorage(), now: () => new Date(2026, 0, 5, 12) }),
        cues: options.cues,
        random: seeded(options.seed ?? 11),
        onSwap: (clip) => swaps.push({ id: clip.id, at: time }),
    });
    const run = (ms: number, step = 1000 / 60) => {
        for (let left = ms; left > 0; left -= step) {
            time += step;
            stage.time += step;
            const loop = stage.clip?.loop;
            if (loop != null && !finishing && stage.time >= loop[1]) stage.time -= loop[1] - loop[0];
            director.advance(step);
        }
    };
    const shortest = () =>
        swaps.slice(1).reduce((low, swap, index) => Math.min(low, swap.at - (swaps[index]?.at ?? 0)), Infinity);
    return { director, stage, swaps, run, shortest };
}

describe("Director", () => {
    it("never swaps clips twice within a second, even under a storm of states", () => {
        const { director, run, shortest, swaps } = setup();
        const random = seeded(3);
        for (let round = 0; round < 1500; round += 1) {
            director.request(STATES[Math.floor(random() * STATES.length)] as MascotState);
            run(20 + random() * 420);
        }
        expect(swaps.length).toBeGreaterThan(100);
        expect(shortest()).toBeGreaterThanOrEqual(MIN_SWAP_MS);
    });

    it("keeps only the latest state that arrives inside the interval", () => {
        const { director, run, swaps } = setup();
        run(1200);
        director.request("thinking");
        run(100);
        director.request("searching");
        run(100);
        director.request("reading");
        run(300);
        director.request("writing");
        run(1500);
        expect(swaps.map((swap) => swap.id.split(".")[0])).toEqual(["idle", "thinking", "writing"]);
    });

    it("ignores a state that appears and disappears inside the interval", () => {
        const { director, run, swaps } = setup();
        run(1200);
        director.request("thinking");
        run(50);
        director.request("searching");
        run(200);
        director.request("thinking");
        run(2500);
        expect(swaps.map((swap) => swap.id.split(".")[0])).toEqual(["idle", "thinking"]);
    });

    it("plays a finished moment to the end before going back to idle", () => {
        const { director, run, swaps, stage } = setup();
        run(1200);
        director.request("done");
        director.request("idle");
        run(200);
        expect(stage.clip?.state).toBe("done");
        run(3200);
        expect(swaps[swaps.length - 1]?.id).toBe("idle.base");
        expect(director.state).toBe("idle");
    });

    it("spaces idle actions between 8 and 20 seconds with irregular gaps", () => {
        const { run, swaps } = setup();
        run(230000, 40);
        const gaps = swaps
            .map((swap, index) => ({ swap, before: swaps[index - 1] }))
            .filter(({ swap, before }) => before?.id === "idle.base" && swap.id !== "idle.base")
            .map(({ swap, before }) => swap.at - (before?.at ?? 0));
        expect(gaps.length).toBeGreaterThan(8);
        for (const gap of gaps) {
            expect(gap).toBeGreaterThanOrEqual(ACT_GAP_MS[0]);
            expect(gap).toBeLessThanOrEqual(ACT_GAP_MS[1] + 50);
        }
        expect(new Set(gaps.map((gap) => Math.round(gap / 250))).size).toBeGreaterThan(5);
    });

    it("changes variant when a working state lasts", () => {
        const { director, run, swaps } = setup();
        director.request("thinking");
        run(45000, 30);
        const played = swaps.map((swap) => swap.id).filter((id) => !id.startsWith("idle"));
        expect(played.length).toBeGreaterThan(2);
        const patient = swaps.find((swap) => swap.id.startsWith("patience"));
        expect(patient?.at).toBeGreaterThanOrEqual(PATIENCE_MS);
        for (let index = 1; index < played.length; index += 1) expect(played[index]).not.toBe(played[index - 1]);
    });

    it("waits for the clips of a state to load and keeps the current one meanwhile", () => {
        const clips = CLIPS.filter((clip) => clip.state !== "searching");
        const { director, run, swaps } = setup({ clips });
        run(1200);
        director.request("searching");
        run(3000);
        expect(swaps.every((swap) => swap.id.startsWith("idle"))).toBe(true);
        clips.push(make("searching.late", "searching"));
        run(100);
        expect(swaps[swaps.length - 1]?.id).toBe("searching.late");
    });

    const kinds = (swaps: { id: string }[]) => swaps.map((swap) => swap.id.split(".")[0]);

    it("falls asleep after minutes without use, stops there and wakes up before anything else", () => {
        const { director, run, swaps } = setup();
        run(SLEEP_AFTER_MS + 6000, 40);
        expect(director.state).toBe("asleep");
        const count = swaps.length;
        run(60000, 40);
        expect(swaps.length).toBe(count);
        expect(director.advance(0)).toBe(Infinity);
        director.request("thinking");
        run(3000);
        expect(kinds(swaps.slice(count))).toEqual(["waking", "thinking"]);
    });

    it("wakes up on a stir and finishes stretching before resting", () => {
        const { director, run, swaps } = setup();
        run(SLEEP_AFTER_MS + 6000, 40);
        const count = swaps.length;
        director.stir();
        run(4000);
        expect(kinds(swaps.slice(count))).toEqual(["waking", "idle"]);
    });

    it("ignores a hover and a click while there is work on screen", () => {
        const { director, run, swaps } = setup();
        director.request("writing");
        run(1500);
        director.request("noticed");
        director.request("nudge");
        run(4000);
        expect(kinds(swaps)).not.toContain("nudge");
        expect(kinds(swaps)).not.toContain("noticed");
        director.request("idle");
        run(1500);
        director.request("nudge");
        run(1200);
        expect(director.state).toBe("nudge");
    });

    it("alternates a reminder with a calm rest while an approval is pending", () => {
        const { director, run, swaps } = setup();
        director.request("approval");
        run(90000, 40);
        const shown = kinds(swaps);
        expect(shown.filter((kind) => kind === "approval").length).toBeGreaterThan(1);
        expect(shown.filter((kind) => kind === "idle").length).toBeGreaterThan(1);
        expect(new Set(shown)).toEqual(new Set(["approval", "idle"]));
    });

    it("shows a themed clip only on its own screen", () => {
        const clips = [...CLIPS, make("using.channel", "using", { topic: "channel" })];
        const generic = setup({ clips });
        generic.director.request("using");
        generic.run(40000, 40);
        expect(generic.swaps.map((swap) => swap.id)).not.toContain("using.channel");
        const themed = setup({ clips });
        themed.director.topic = "channel";
        themed.director.request("thinking");
        themed.run(120000, 40);
        expect(themed.swaps.map((swap) => swap.id)).toContain("using.channel");
    });

    it("shows a dated clip only on its day, only while waiting", () => {
        const clips = [...CLIPS, make("date.day", "idle", { cue: "june", weight: "rare" })];
        const other = setup({ clips, cues: () => [] });
        other.run(200000, 40);
        expect(other.swaps.map((swap) => swap.id)).not.toContain("date.day");
        const day = setup({ clips, cues: () => ["june"] });
        day.run(200000, 40);
        const count = day.swaps.filter((swap) => swap.id === "date.day").length;
        expect(count).toBeGreaterThan(0);
        expect(count).toBeLessThan(3);
        const busy = setup({ clips, cues: () => ["june"] });
        for (const state of ["thinking", "approval", "error"] as const) {
            busy.director.request(state);
            busy.run(state === "error" ? 2500 : 60000, 40);
        }
        expect(busy.swaps.map((swap) => swap.id)).not.toContain("date.day");
    });

    it("wears the helmet only for a risky change and calls a second time only once", () => {
        const clips = [...CLIPS, make("approval.risk", "approval", { cue: "risk" }), make("approval.call", "approval", { cue: "waiting" })];
        const safe = setup({ clips });
        safe.director.request("approval");
        safe.run(150000, 40);
        const calls = safe.swaps.filter((swap) => swap.id === "approval.call");
        expect(calls).toHaveLength(1);
        expect(calls[0]?.at).toBeGreaterThanOrEqual(SECOND_CALL_MS);
        expect(safe.swaps.map((swap) => swap.id)).not.toContain("approval.risk");
        const risky = setup({ clips });
        risky.director.cues = ["risk"];
        risky.director.request("approval");
        risky.run(3000);
        expect(risky.stage.clip?.id).toBe("approval.risk");
    });

    it("climbs the podium only when the moment says so", () => {
        const clips = [...CLIPS, make("done.podium", "done", { cue: "spree", weight: "rare" })];
        const { director, run, stage } = setup({ clips });
        run(1200);
        director.request("done");
        run(1200);
        expect(stage.clip?.id).not.toBe("done.podium");
        run(3000);
        director.request("done", "spree");
        run(1200);
        expect(stage.clip?.id).toBe("done.podium");
    });
});
