import { EASES, clamp, mix, type Ease, type EaseName } from "./ease";
import { C, CHANNELS, FACES, type Channel, type FaceName, type FaceShape, type PoseBuffer } from "./pose";

export const STATES = [
    "idle",
    "listening",
    "thinking",
    "patience",
    "writing",
    "searching",
    "reading",
    "using",
    "approval",
    "done",
    "declined",
    "error",
    "offline",
    "hello",
    "noticed",
    "nudge",
    "asleep",
    "waking",
    "erased",
    "online",
    "dizzy",
    "sulk",
] as const;

export type MascotState = (typeof STATES)[number];
export const TOPICS = ["settings", "flow", "channel", "calendar", "numbers", "knowledge"] as const;

export type MascotTopic = (typeof TOPICS)[number];

const CUES = [
    "long",
    "risk",
    "waiting",
    "spree",
    "morning",
    "night",
    "new-year",
    "carnival",
    "easter",
    "june",
    "customer",
    "children",
    "halloween",
    "christmas",
] as const;

export type Cue = (typeof CUES)[number];
export type Weight = "common" | "uncommon" | "rare";

export type Key = readonly [time: number, value: number, ease?: EaseName];

export const PROP_CHANNELS = ["x", "y", "rot", "k", "stretch", "show", "level"] as const;
export type PropChannel = (typeof PROP_CHANNELS)[number];
export type PropAnchor = "stage" | "head" | "face";

export type PropUse = {
    id: string;
    kind: string;
    anchor?: PropAnchor;
    follow?: number;
    move: Partial<Record<PropChannel, readonly Key[]>>;
};

export type ClipSource = {
    id: string;
    state: MascotState;
    weight: Weight;
    role?: "base" | "act";
    duration: number;
    loop?: readonly [from: number, to: number];
    faces?: readonly (readonly [time: number, face: FaceName | FaceShape, duration?: number])[];
    gaze?: readonly (readonly [time: number, x: number, y: number, duration?: number])[];
    move?: Partial<Record<Channel, readonly Key[]>>;
    blinks?: readonly number[];
    autoBlink?: boolean;
    glances?: boolean;
    breathes?: boolean;
    topic?: MascotTopic;
    cue?: Cue;
    opens?: "rest" | "asleep" | "hidden";
    holds?: boolean;
    still?: number;
    props?: readonly PropUse[];
};

type Track = {
    times: Float64Array;
    values: Float64Array;
    eases: Ease[];
    cursor: number;
};

type FaceStep = { time: number; duration: number; values: readonly (readonly [number, number])[] };
type GazeStep = { time: number; duration: number; x: number; y: number };

export type CompiledProp = {
    id: string;
    kind: string;
    anchor: PropAnchor;
    follow: number;
    tracks: readonly (Track | null)[];
    start: number;
    end: number;
};

export type Clip = {
    source: ClipSource;
    id: string;
    state: MascotState;
    weight: Weight;
    role: "base" | "act";
    topic: MascotTopic | null;
    cue: Cue | null;
    duration: number;
    loop: readonly [number, number] | null;
    props: readonly CompiledProp[];
    blinks: readonly number[];
    sample: (time: number, pose: PoseBuffer) => void;
    motion: readonly (readonly [number, number])[];
    starts: readonly number[];
};

export const BLINK_MS = 190;
const PROP_REST = [0, 0, 0, 1, 1, 1, 0] as const;

const MULTIPLIED = new Set<Channel>(["open", "size"]);
const NEUTRAL: Partial<Record<Channel, number>> = { k: 1, sy: 1, sizeL: 1, sizeR: 1, open: 1, size: 1, wide: 1, veil: 1 };

function compileTrack(keys: readonly Key[], label: string): Track {
    const times = new Float64Array(keys.length);
    const values = new Float64Array(keys.length);
    const eases: Ease[] = [];
    keys.forEach(([time, value, ease], index) => {
        if (index > 0 && time <= (times[index - 1] as number)) {
            throw new Error(`mascot: ${label} has keys out of order at ${time}`);
        }
        times[index] = time;
        values[index] = value;
        eases.push(EASES[ease ?? "soft"]);
    });
    return { times, values, eases, cursor: 1 };
}

function sampleTrack(track: Track, time: number): number {
    const { times, values, eases } = track;
    const last = times.length - 1;
    if (time <= (times[0] as number)) return values[0] as number;
    if (time >= (times[last] as number)) return values[last] as number;
    let index = track.cursor;
    if ((times[index - 1] as number) > time) index = 1;
    while ((times[index] as number) < time) index += 1;
    track.cursor = index;
    const from = times[index - 1] as number;
    const span = (times[index] as number) - from;
    return mix(
        values[index - 1] as number,
        values[index] as number,
        (eases[index] as Ease)((time - from) / span),
    );
}

function trackMotion(track: Track, into: [number, number][], starts: number[]): void {
    for (let index = 1; index < track.times.length; index += 1) {
        if (track.values[index] !== track.values[index - 1]) {
            into.push([track.times[index - 1] as number, track.times[index] as number]);
            if (track.eases[index] !== EASES.linear) starts.push(track.times[index - 1] as number);
        }
    }
}

function mergeIntervals(list: [number, number][]): [number, number][] {
    const sorted = [...list].sort((a, b) => a[0] - b[0]);
    const merged: [number, number][] = [];
    for (const [start, end] of sorted) {
        const previous = merged[merged.length - 1];
        if (previous !== undefined && start <= previous[1] + 34) previous[1] = Math.max(previous[1], end);
        else merged.push([start, end]);
    }
    return merged;
}

export function defineClip(source: ClipSource): Clip {
    const motion: [number, number][] = [];
    const starts: number[] = [];
    const channels: { slot: number; multiply: boolean; track: Track }[] = [];
    for (const name of CHANNELS) {
        const keys = source.move?.[name];
        if (keys === undefined || keys.length === 0) continue;
        const track = compileTrack(keys, `${source.id}.${name}`);
        trackMotion(track, motion, starts);
        channels.push({ slot: C[name], multiply: MULTIPLIED.has(name), track });
    }
    const faces: FaceStep[] = (source.faces ?? []).map(([time, shape, duration = 220]) => {
        const values = Object.entries(typeof shape === "string" ? FACES[shape] : shape)
            .filter(([name]) => name !== "sizeL" && name !== "sizeR")
            .map(([name, value]) => [C[name as Channel], value] as const);
        motion.push([time, time + duration]);
        starts.push(time);
        return { time, duration, values };
    });
    const gaze: GazeStep[] = (source.gaze ?? []).map(([time, x, y, duration = 170]) => {
        motion.push([time, time + duration]);
        starts.push(time);
        return { time, duration, x, y };
    });
    for (const time of source.blinks ?? []) motion.push([time, time + BLINK_MS]);
    starts.push(...(source.blinks ?? []));

    const props = (source.props ?? []).map((prop): CompiledProp => {
        const label = `${source.id}.${prop.id}`;
        const own: [number, number][] = [];
        const tracks = PROP_CHANNELS.map((name) => {
            const keys = prop.move[name];
            if (keys === undefined || keys.length === 0) return null;
            const track = compileTrack(keys, `${label}.${name}`);
            trackMotion(track, own, starts);
            return track;
        });
        motion.push(...own);
        return {
            id: prop.id,
            kind: prop.kind,
            anchor: prop.anchor ?? "stage",
            follow: prop.follow ?? 4,
            tracks,
            start: own.reduce((low, [from]) => Math.min(low, from), Infinity),
            end: own.reduce((high, [, to]) => Math.max(high, to), 0),
        };
    });

    const base = new Float64Array(CHANNELS.length);
    for (const name of CHANNELS) base[C[name]] = NEUTRAL[name] ?? 0;
    const hi = Object.entries(FACES.hi).map(([name, value]) => [C[name as Channel], value] as const);

    return {
        source,
        id: source.id,
        state: source.state,
        weight: source.weight,
        role: source.role ?? "act",
        topic: source.topic ?? null,
        cue: source.cue ?? null,
        duration: source.duration,
        loop: source.loop ?? null,
        props,
        blinks: source.blinks ?? [],
        motion: mergeIntervals(motion),
        starts: [...new Set(starts)].sort((a, b) => a - b),
        sample: (time, pose) => {
            pose.set(base);
            for (const [slot, value] of hi) pose[slot] = value;
            for (const step of faces) {
                if (time <= step.time) break;
                const progress = EASES.soft(clamp((time - step.time) / step.duration));
                for (const [slot, value] of step.values) pose[slot] = mix(pose[slot] as number, value, progress);
            }
            for (const step of gaze) {
                if (time <= step.time) break;
                const progress = EASES.move(clamp((time - step.time) / step.duration));
                pose[C.dx] = mix(pose[C.dx] as number, step.x, progress);
                pose[C.dy] = mix(pose[C.dy] as number, step.y, progress);
            }
            for (const { slot, multiply, track } of channels) {
                const value = sampleTrack(track, time);
                if (multiply) pose[slot] = (pose[slot] as number) * value;
                else if (slot >= C.mw || slot === C.dx || slot === C.dy) pose[slot] = (pose[slot] as number) + value;
                else pose[slot] = value;
            }
        },
    };
}

export function sampleProp(prop: CompiledProp, time: number, into: Float64Array): void {
    for (let index = 0; index < PROP_CHANNELS.length; index += 1) {
        const track = prop.tracks[index];
        into[index] = track === null || track === undefined ? (PROP_REST[index] as number) : sampleTrack(track, time);
    }
}
