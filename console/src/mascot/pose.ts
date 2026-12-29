export const CHANNELS = [
    "x",
    "y",
    "rot",
    "k",
    "sy",
    "skew",
    "tail",
    "ground",
    "wide",
    "veil",
    "dx",
    "dy",
    "open",
    "arcL",
    "arcR",
    "size",
    "sizeL",
    "sizeR",
    "mw",
    "m1",
    "m2",
    "mx",
    "my",
] as const;

export type Channel = (typeof CHANNELS)[number];

export const C = Object.fromEntries(CHANNELS.map((name, index) => [name, index])) as Record<
    Channel,
    number
>;

export type PoseBuffer = Float64Array;

export type Expression = Partial<Record<Channel, number>>;

const HI = {
    open: 1,
    arcL: 0,
    arcR: 0,
    size: 1,
    sizeL: 1,
    sizeR: 1,
    mw: 30,
    m1: 24,
    m2: 24,
    mx: 0,
    my: 16,
} as const satisfies Expression;

export type FaceShape = { [K in keyof typeof HI]: number };

const face = (change: Partial<FaceShape>): FaceShape => ({ ...HI, ...change });

export const FACES = {
    hi: face({}),
    calm: face({ mw: 24, m1: 18, m2: 18 }),
    bright: face({ mw: 32, m1: 27, m2: 30, my: 14 }),
    read: face({ open: 0.86, mw: 17, m1: 10, m2: 10, mx: 2, my: 19 }),
    think: face({ mw: 13, m1: 5, m2: 5, mx: 8, my: 20 }),
    doubt: face({ mw: 12, m1: -3, m2: -3, mx: 4, my: 20, size: 1.06 }),
    notice: face({ size: 1.28, mw: 8, m1: -11, m2: 13, my: 27 }),
    show: face({ mw: 25, m1: 20, m2: 20, mx: 4 }),
    serene: face({ arcL: -1, arcR: -1, mw: 19, m1: 14, m2: 14, my: 17 }),
    cheer: face({ arcL: 1, arcR: 1, mw: 28, m1: 6, m2: 44, my: 10 }),
    wink: face({ arcL: 1, mw: 28, m1: 25, m2: 25, mx: 2 }),
    effort: face({ arcL: -1, arcR: -1, mw: 13, m1: -1, m2: -1, my: 18 }),
    serious: face({ mw: 11, m1: 0, m2: 0, my: 20 }),
    sheepish: face({ size: 0.94, mw: 24, m1: 4, m2: 4, my: 20 }),
    whistle: face({ mw: 4.5, m1: -7, m2: 8, mx: 9, my: 24 }),
    yawn: face({ arcL: -1, arcR: -1, mw: 13, m1: -14, m2: 22, my: 26 }),
    blow: face({ mw: 5.5, m1: -8, m2: 9, mx: 6, my: 24, size: 0.94 }),
    munch: face({ mw: 13, m1: 2, m2: 2, my: 21 }),
    asleep: face({ arcL: -1, arcR: -1, mw: 8, m1: -5, m2: 8, my: 23 }),
    proud: face({ arcL: 1, arcR: 1, mw: 24, m1: 20, m2: 20 }),
    grimace: face({ arcL: 1, arcR: 1, mw: 17, m1: -5, m2: 5, my: 21 }),
    talk: face({ mw: 13, m1: -9, m2: 15, my: 20 }),
    hope: face({ size: 1.2, mw: 15, m1: 12, m2: 12, my: 20 }),
} satisfies Record<string, FaceShape>;

export type FaceName = keyof typeof FACES;

export function restPose(): PoseBuffer {
    const pose = new Float64Array(CHANNELS.length);
    pose[C.k] = 1;
    pose[C.sy] = 1;
    pose[C.wide] = 1;
    pose[C.veil] = 1;
    for (const [name, value] of Object.entries(FACES.hi)) pose[C[name as Channel]] = value;
    return pose;
}
