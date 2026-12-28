import { describe, expect, it } from "vitest";
import { PROP_CHANNELS, sampleProp, type Clip } from "./clip";
import { CLIPS } from "./lab/clips";
import { Player } from "./player";
import { C, CHANNELS, restPose } from "./pose";
import { hasProp } from "./props";
import { Rig } from "./rig";
import { seeded } from "./testing";

const FRAME = 1000 / 60;

function stage() {
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    return { svg, player: new Player(new Rig(svg, 64), { random: seeded(4) }) };
}

const visible = (clip: Clip, time: number) =>
    clip.props.filter((prop) => {
        const values = new Float64Array(PROP_CHANNELS.length);
        sampleProp(prop, time, values);
        const drawn = prop.kind === "scribble" || prop.kind === "word" ? (values[6] as number) > 0.01 : true;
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

describe("pilot clips", () => {
    it("has twelve distinct clips and only registered props", () => {
        expect(CLIPS).toHaveLength(12);
        expect(new Set(CLIPS.map((clip) => clip.id)).size).toBe(12);
        for (const clip of CLIPS) for (const prop of clip.props) expect(hasProp(prop.kind)).toBe(true);
    });

    it.each(CLIPS.map((clip) => [clip.id, clip] as const))("%s starts and ends at rest with no props left", (_, clip) => {
        const rest = restPose();
        const pose = restPose();
        expect(clip.duration).toBeGreaterThan(1200);
        for (const time of [0, clip.duration]) {
            clip.sample(time, pose);
            CHANNELS.forEach((name, slot) => expect(pose[slot], `${name} at ${time}`).toBeCloseTo(rest[slot] as number, 3));
            expect(visible(clip, time)).toEqual([]);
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
                if (prop.kind === "word" && (a[6] as number) < 0.1 && (b[6] as number) < 0.1) continue;
                PROP_CHANNELS.forEach((name, slot) => expect(b[slot], `${prop.id} ${name}`).toBeCloseTo(a[slot] as number, 0));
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
            for (let time = 0; time < until; time += FRAME) player.advance(FRAME);
            const before = Float64Array.from(player.pose);
            player.play(second);
            player.advance(FRAME);
            for (const [name, limit] of Object.entries(LIMITS)) {
                const slot = C[name as keyof typeof C];
                const jump = Math.abs((player.pose[slot] as number) - (before[slot] as number));
                expect(jump, `${first.id} to ${second.id} at ${Math.round(until)}: ${name}`).toBeLessThan(limit);
            }
        }
    });

    it("throws the old props away and removes them from the tree", () => {
        const { svg, player } = stage();
        const clip = (id: string) => CLIPS.find((entry) => entry.id === id) as Clip;
        player.play(clip("searching.magnifier"));
        for (let time = 0; time < 2000; time += FRAME) player.advance(FRAME);
        expect(svg.querySelectorAll('[data-prop="magnifier"]')).toHaveLength(1);
        player.play(clip("done.jump"));
        player.advance(FRAME);
        expect(svg.querySelectorAll('[data-prop="magnifier"]')).toHaveLength(1);
        for (let time = 0; time < 600; time += FRAME) player.advance(FRAME);
        expect(svg.querySelectorAll('[data-prop="magnifier"]')).toHaveLength(0);
    });

    it("never mirrors the body nor moves the eyes apart", () => {
        const { player } = stage();
        for (const clip of CLIPS) {
            player.play(clip);
            for (let time = 0; time < clip.duration; time += FRAME) {
                player.advance(FRAME);
                const [a, b, c, d] = player.rig.matrix;
                expect(a * d - b * c).toBeGreaterThan(0);
                expect(a).toBeGreaterThan(0);
            }
        }
    });
});
