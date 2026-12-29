import { describe, expect, it } from "vitest";
import { mascotLab } from "../i18n/pt-BR/mascotLab";
import { PROP_CHANNELS, STATES, TOPICS, sampleProp, type Clip } from "./clip";
import { ClipLibrary } from "./clips";
import { REST_BODY } from "./geometry";
import { CLIPS } from "./lab/clips";
import { Player } from "./player";
import { C, CHANNELS, restPose } from "./pose";
import { hasProp } from "./props";
import { Rig } from "./rig";
import { seeded } from "./testing";

const FRAME = 1000 / 60;

function stage(size = 64) {
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    return { svg, player: new Player(new Rig(svg, size), { random: seeded(4) }) };
}

const visible = (clip: Clip, time: number) =>
    clip.props.filter((prop) => {
        const values = new Float64Array(PROP_CHANNELS.length);
        sampleProp(prop, time, values);
        const drawn = LINES.has(prop.kind) ? (values[6] as number) > 0.01 : true;
        return drawn && (values[3] as number) * (values[5] as number) > 0.01;
    });

const LIMITS: Partial<Record<(typeof CHANNELS)[number], number>> = {
    x: 6,
    y: 9,
    rot: 5,
    k: 0.05,
    sy: 0.08,
    skew: 2.5,
    dx: 6,
    dy: 6,
};

const LINES = new Set(["scribble", "word", "brick"]);
const COMMON_STATES = STATES.filter((state) => state !== "idle");
const OUTLINE = (REST_BODY.match(/-?\d+(\.\d+)?/g) ?? []).map(Number);

const clipOf = (id: string) => CLIPS.find((entry) => entry.id === id) as Clip;

function outside(player: Player): number {
    const [left, top, right, bottom] = player.rig.frame;
    const [a, b, c, d, e, f] = player.rig.matrix as unknown as readonly [number, number, number, number, number, number];
    let worst = -Infinity;
    for (let index = 0; index + 1 < OUTLINE.length; index += 2) {
        const px = OUTLINE[index] as number;
        const py = OUTLINE[index + 1] as number;
        const x = a * px + c * py + e;
        const y = b * px + d * py + f;
        worst = Math.max(worst, left - x, top - y, x - right, y - bottom);
    }
    return worst;
}

const NAMED = CLIPS.map((clip) => [clip.id, clip] as const);

describe("mascot clips", () => {
    it("has the pilot and common sets, distinct and with only registered props", () => {
        expect(CLIPS.length).toBeGreaterThan(48);
        expect(new Set(CLIPS.map((clip) => clip.id)).size).toBe(CLIPS.length);
        for (const clip of CLIPS) for (const prop of clip.props) expect(hasProp(prop.kind)).toBe(true);
    });

    it("covers every state and every topic", () => {
        for (const state of COMMON_STATES) expect(CLIPS.some((clip) => clip.state === state), state).toBe(true);
        for (const topic of TOPICS) expect(CLIPS.some((clip) => clip.topic === topic), topic).toBe(true);
        expect(CLIPS.some((clip) => clip.state === "using" && clip.topic === null)).toBe(true);
    });

    it.each(NAMED)("%s starts and ends at rest with no props left", (_, clip) => {
        const rest = restPose();
        const pose = restPose();
        const opens = clip.source.opens ?? "rest";
        expect(clip.duration).toBeGreaterThan(1200);
        for (const time of [0, clip.duration]) {
            if (time === 0 && opens !== "rest") continue;
            if (time > 0 && clip.source.holds === true) continue;
            clip.sample(time, pose);
            CHANNELS.forEach((name, slot) => expect(pose[slot], `${name} at ${time}`).toBeCloseTo(rest[slot] as number, 3));
            expect(visible(clip, time)).toEqual([]);
        }
    });

    it("wakes up from exactly the pose it fell asleep in", () => {
        const [nap, wake] = [clipOf("asleep.nap"), clipOf("waking.pop")];
        const [before, after] = [restPose(), restPose()];
        nap.sample(nap.duration, before);
        wake.sample(0.001, after);
        for (const name of ["x", "y", "rot", "k", "sy", "dx", "dy"] as const) {
            expect(after[C[name]], name).toBeCloseTo(before[C[name]] as number, 2);
        }
        for (const prop of nap.props) {
            const twin = wake.props.find((entry) => entry.id === prop.id && entry.kind === prop.kind);
            const [a, b] = [new Float64Array(PROP_CHANNELS.length), new Float64Array(PROP_CHANNELS.length)];
            sampleProp(prop, nap.duration, a);
            sampleProp(twin as NonNullable<typeof twin>, 0, b);
            PROP_CHANNELS.forEach((name, slot) => expect(b[slot], `${prop.id} ${name}`).toBeCloseTo(a[slot] as number, 2));
        }
    });

    it.each(NAMED)("%s keeps the body and the props inside the frame at every size", (_, clip) => {
        for (const size of [40, 64, 160]) {
            const { player } = stage(size);
            player.play(clip);
            const until = clip.loop === null ? clip.duration : clip.loop[1];
            for (let time = 0; time < until; time += FRAME * 2) {
                player.advance(FRAME * 2);
                expect(outside(player), `body at ${Math.round(player.time)} and ${size}px`).toBeLessThan(1);
            }
            expect(player.spill.amount, `${player.spill.prop} at ${player.spill.at} and ${size}px`).toBeLessThan(3);
        }
    });

    it.each(CLIPS.filter((clip) => clip.loop !== null).map((clip) => [clip.id, clip] as const))(
        "%s loops without a seam",
        (_, clip) => {
            const [from, to] = clip.loop as readonly [number, number];
            const start = restPose();
            const end = restPose();
            clip.sample(from, start);
            clip.sample(to, end);
            CHANNELS.forEach((name, slot) => expect(end[slot], name).toBeCloseTo(start[slot] as number, 1));
            for (const prop of clip.props) {
                const a = new Float64Array(PROP_CHANNELS.length);
                const b = new Float64Array(PROP_CHANNELS.length);
                sampleProp(prop, from, a);
                sampleProp(prop, to, b);
                const shown = (values: Float64Array) => (values[3] as number) * (values[5] as number);
                expect(shown(b)).toBeCloseTo(shown(a), 1);
                if (shown(a) < 0.01) continue;
                if (LINES.has(prop.kind) && (a[6] as number) < 0.1 && (b[6] as number) < 0.1) continue;
                PROP_CHANNELS.forEach((name, slot) => {
                    const turns = name === "rot" ? 360 : Infinity;
                    const gap = Math.abs((b[slot] as number) - (a[slot] as number));
                    expect(Math.min(gap % turns, turns - (gap % turns)), `${prop.id} ${name}`).toBeLessThan(0.5);
                });
            }
        },
    );
});

describe("Player", () => {
    it("interrupts any clip at any point without a jump in the body or the gaze", () => {
        const random = seeded(21);
        for (let round = 0; round < 120; round += 1) {
            const { player } = stage();
            const first = CLIPS[Math.floor(random() * CLIPS.length)] as Clip;
            const second = CLIPS[Math.floor(random() * CLIPS.length)] as Clip;
            player.play(first);
            const until = 1000 + random() * (first.duration - 1000);
            let earlier = Float64Array.from(player.pose);
            let before = earlier;
            for (let time = 0; time < until; time += FRAME) {
                player.advance(FRAME);
                earlier = before;
                before = Float64Array.from(player.pose);
            }
            player.play(second);
            player.advance(FRAME);
            expect(outside(player), `${first.id} to ${second.id}`).toBeLessThan(6);
            for (const [name, limit] of Object.entries(LIMITS)) {
                const slot = C[name as keyof typeof C];
                const pace = Math.abs((before[slot] as number) - (earlier[slot] as number));
                const jump = Math.abs((player.pose[slot] as number) - (before[slot] as number)) - pace;
                expect(jump, `${first.id} to ${second.id} at ${Math.round(until)}: ${name}`).toBeLessThan(limit);
            }
        }
    });

    it("reacts to a look and a press at once without leaving the clip", () => {
        const { player } = stage();
        player.play(clipOf("writing.pencil"));
        for (let time = 0; time < 1500; time += FRAME) player.advance(FRAME);
        const calm = Float64Array.from(player.pose);
        player.look({ x: -1, y: -1 });
        player.press(1);
        for (let time = 0; time < 120; time += FRAME) player.advance(FRAME);
        expect(player.clip?.id).toBe("writing.pencil");
        expect(player.pose[C.sy] as number).toBeLessThan((calm[C.sy] as number) - 0.03);
        for (let time = 0; time < 400; time += FRAME) player.advance(FRAME);
        expect(player.pose[C.dx] as number).toBeLessThan(-8);
    });

    it("asks for no more frames once it is fast asleep", () => {
        const { player } = stage();
        const nap = clipOf("asleep.nap");
        player.play(nap);
        let need = 0;
        for (let time = 0; time < nap.duration + 1500; time += FRAME) need = player.advance(FRAME);
        expect(need).toBe(Infinity);
    });

    it.each(["error.shrink", "reading.scroll", "done.jump", "thinking.kettle"])("shows the bursts of %s on time at the saving frame rate", (id) => {
        const [full, saving] = [stage(40).player, stage(40).player];
        for (const player of [full, saving]) {
            player.play(clipOf(id));
            player.finish();
        }
        const top = (player: Player) => (player.rig.matrix[3] * -80 + player.rig.matrix[5]) * player.rig.pixels;
        let [due, held, paints, ticks, shown, late] = [0, 0, 0, 0, 0, 0];
        for (let time = 0; time < clipOf(id).duration; time += FRAME) {
            full.advance(FRAME);
            held += FRAME;
            ticks += 1;
            if (time >= due - 5) {
                due = time + Math.max(FRAME, saving.advance(held));
                held = 0;
                paints += 1;
                shown = top(saving);
            }
            late = Math.max(late, Math.abs(top(full) - shown));
        }
        expect(late).toBeLessThan(3);
        expect(paints / ticks).toBeLessThan(0.75);
    });

    it("throws the old props away and removes them from the tree", () => {
        const { svg, player } = stage();
        player.play(clipOf("searching.magnifier"));
        for (let time = 0; time < 2000; time += FRAME) player.advance(FRAME);
        expect(svg.querySelectorAll('[data-prop="magnifier"]')).toHaveLength(1);
        player.play(clipOf("done.jump"));
        player.advance(FRAME);
        expect(svg.querySelectorAll('[data-prop="magnifier"]')).toHaveLength(1);
        for (let time = 0; time < 600; time += FRAME) player.advance(FRAME);
        expect(svg.querySelectorAll('[data-prop="magnifier"]')).toHaveLength(0);
    });

    it.each(NAMED)("%s never mirrors the body", (_, clip) => {
        const { player } = stage();
        player.play(clip);
        let [area, width] = [Infinity, Infinity];
        for (let time = 0; time < clip.duration; time += FRAME) {
            player.advance(FRAME);
            const [a, b, c, d] = player.rig.matrix;
            area = Math.min(area, a * d - b * c);
            width = Math.min(width, a);
        }
        expect(area).toBeGreaterThan(0);
        expect(width).toBeGreaterThan(0);
    });
});

describe("clip library", () => {
    it("reaches every clip of the lab and nothing else", async () => {
        const library = new ClipLibrary();
        await Promise.all(STATES.map((state) => library.load(state)));
        await library.warm();
        await library.dates();
        const reached = STATES.flatMap((state) => library.get(state).map((clip) => clip.id));
        expect(reached.sort()).toEqual(CLIPS.map((clip) => clip.id).sort());
    });
});

describe("lab", () => {
    it("names every clip", () => {
        expect(Object.keys(mascotLab.clipNames).sort()).toEqual(CLIPS.map((clip) => clip.id).sort());
    });
});
