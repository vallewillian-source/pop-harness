import "../props";
import { defineClip, type Key } from "../../clip";
import { registerProp } from "../../props";
import { fall, flight, hop, part, shown, step, wave } from "../kit";

registerProp("bubble", {
    layer: "front",
    leave: "fade",
    box: [-40, -40, 40, 40],
    draw: () =>
        `<circle class="mascot-drop" r="36" fill-opacity=".42"/><circle class="mascot-line-sky" r="36" stroke-width="7"/><path fill="none" stroke="#fff" stroke-width="7" stroke-linecap="round" d="M-20 -8Q-17 -20 -5 -22"/>`,
});

registerProp("spatter", {
    layer: "front",
    leave: "fade",
    box: [-50, -50, 50, 50],
    draw: () =>
        `<path class="mascot-line-sky" stroke-width="9" d="M0 -34V-45M29 -17L39 -23M29 17L39 23M0 34V45M-29 17L-39 23M-29 -17L-39 -23"/>`,
});

const POP = 4300;

export const idleBubble = defineClip({
    id: "idle.bubble",
    state: "idle",
    weight: "uncommon",
    duration: 6500,
    faces: [
        [100, "yawn", 260],
        [620, "blow", 180],
        [2150, "bright", 220],
        [3500, "hope", 220],
        [POP, "effort", 70],
        [4900, { open: 1, arcL: -1, arcR: 0, size: 1, sizeL: 1, sizeR: 1, mw: 13, m1: 2, m2: 2, mx: 0, my: 21 }, 160],
        [5350, "cheer", 160],
        [6150, "hi", 260],
    ],
    gaze: [
        [100, 0, -6, 220],
        [580, 13, 6, 180],
        [2250, 21, -3, 260],
        [2700, 16, -14, 260],
        [3200, 2, -17, 260],
        [3900, 0, -12, 260],
        [POP, 0, 0, 90],
    ],
    blinks: [2230],
    autoBlink: false,
    move: {
        k: step(560, 1, 0.92, 5700),
        x: [[560, 0], [900, -22, "soft"], [2150, -26, "soft"], [2700, -8, "soft"], [5000, 0, "soft"]],
        rot: [[560, 0], [900, 7, "soft"], [2150, 9, "soft"], [2700, 0, "settle"], [3300, -3, "sway"], [POP, 0, "sway"], ...wave(5350, 4, 110, 5, 0, 0.6).slice(1)],
        sy: [
            [100, 1],
            [540, 1.12, "soft"],
            [900, 0.98, "soft"],
            [2150, 0.86, "soft"],
            [2420, 1.05, "enter"],
            [2900, 1, "soft"],
            [3700, 1.05, "sway"],
            [POP, 1.05],
            [POP + 90, 0.8, "enter"],
            [POP + 520, 1, "settle"],
        ],
    },
    props: [
        {
            id: "bubble",
            kind: "bubble",
            move: {
                ...flight([[680, 8, 34], [1450, 34, 46, "soft"], [2200, 66, 54, "soft"], [2620, 108, -10, "soft"], [3150, 84, -112], [3600, 14, -138], [POP, 0, -56, "fall"]]),
                k: [[680, 0], [860, 0.18, "soft"], [1200, 0.36, "soft"], [1330, 0.34], [1750, 0.66, "soft"], [1870, 0.63], [2200, 0.9, "soft"], [2400, 1, "settle"]],
                stretch: [[2200, 0.92], [2420, 1.1, "soft"], [2760, 0.94, "sway"], [3100, 1.05, "sway"], [3500, 0.96, "sway"], [POP - 60, 1.02, "sway"], [POP, 0.8, "enter"]],
                show: shown(680, POP),
            },
        },
        {
            id: "spatter",
            kind: "spatter",
            move: {
                x: [[POP, 0]],
                y: [[POP, -56]],
                k: [[POP, 0.7], [POP + 200, 1.15, "enter"]],
                show: [[POP - 1, 0], [POP, 1, "hold"], [POP + 120, 1], [POP + 260, 0]],
            },
        },
    ],
});

const HICS = [
    [700, 16],
    [1560, 12],
    [4150, 40],
] as const;

export const idleHiccup = defineClip({
    id: "idle.hiccup",
    state: "idle",
    weight: "uncommon",
    duration: 6300,
    faces: [
        [640, "notice", 60],
        [980, "doubt", 200],
        [1500, "notice", 60],
        [1880, "serious", 180],
        [2250, "effort", 200],
        [3500, { open: 1, arcL: -1, arcR: 0, size: 1, sizeL: 1, sizeR: 1.1, mw: 11, m1: 0, m2: 0, mx: 0, my: 20 }, 160],
        [4090, "notice", 50],
        [4750, "sheepish", 240],
        [5850, "hi", 260],
    ],
    gaze: [
        [1000, 14, -4, 200],
        [1500, 0, 0, 60],
        [1950, -10, 2, 200],
        [2250, 0, 4, 180],
        [3560, 16, -10, 220],
        [4100, 0, -8, 60],
        [4800, 14, 8, 220],
        [5700, 0, 0, 220],
    ],
    blinks: [1130, 4900],
    autoBlink: false,
    move: {
        y: HICS.flatMap(([at, height]) => hop(at, height, 0, height > 20 ? 150 : 80)),
        sy: [
            ...HICS.slice(0, 2).flatMap(([at]): Key[] => [[at - 40, 1], [at + 60, 1.13, "enter"], [at + 190, 0.93, "enter"], [at + 520, 1, "settle"]]),
            [2250, 1],
            [2600, 1.1, "soft"],
            [3900, 1.17, "soft"],
            [4100, 0.86, "soft"],
            [4220, 1.24, "enter"],
            [4420, 1.05, "soft"],
            [4500, 0.8, "enter"],
            [5050, 1, "settle"],
        ],
        rot: [[2250, 0], ...Array.from({ length: 17 }, (_, index): Key => [2500 + index * 95, (index % 2 ? -1 : 1) * (0.4 + index * 0.11), "sway"]), [4180, -7, "enter"], [4900, 0, "settle"]],
        ground: [[4100, 0], [4200, 1, "soft"], [4460, 1], [4800, 0, "soft"]],
    },
});

const PLANE = `<path class="mascot-shade" d="M-26 4L-12 24L2 6Z"/><path class="mascot-paper" d="M42 -4L-38 -22L-24 4L2 7Z"/><path class="mascot-main" d="M42 -4L-24 4L-12 24L2 6Z"/>`;

registerProp("plane-behind", { layer: "back", box: [-38, -22, 42, 24], draw: () => PLANE });
registerProp("plane", { layer: "front", box: [-38, -22, 42, 24], draw: () => PLANE });
registerProp("plane-back", { layer: "front", box: [-42, -22, 38, 24], draw: () => `<g transform="scale(-1 1)">${PLANE}</g>` });

export const idlePlane = defineClip({
    id: "idle.plane",
    state: "idle",
    weight: "uncommon",
    duration: 8200,
    faces: [
        [160, "notice", 160],
        [1500, "doubt", 200],
        [2620, "notice", 90],
        [2860, "effort", 90],
        [3700, "sheepish", 200],
        [4650, "hope", 200],
        [5450, "proud", 200],
        [6500, "bright", 160],
        [7750, "hi", 260],
    ],
    gaze: [
        [120, -21, -8, 160],
        [620, -8, -15, 200],
        [1000, 19, -13, 260],
        [1950, 21, 2, 240],
        [2820, 0, 8, 90],
        [3650, -21, -6, 220],
        [4350, -14, -16, 200],
        [5000, 0, -17, 240],
        [6550, 16, -14, 240],
        [7600, 0, 0, 220],
    ],
    blinks: [1480, 3900, 5700],
    autoBlink: false,
    move: {
        k: step(120, 1, 0.9, 7000),
        rot: [[120, 0], [500, -6, "soft"], [1150, 6, "sway"], [2600, 6], [2860, 0, "enter"], [3600, 0], [3950, -6, "soft"], [4900, 0, "sway"], [6100, 0], [6330, -9, "soft"], [6560, 8, "exit"], [7100, 0, "settle"]],
        sy: [
            [2600, 1],
            [2700, 1.08, "enter"],
            [2920, 0.69, "enter"],
            [3480, 0.69],
            [3900, 1.1, "enter"],
            [4300, 1, "soft"],
            [5200, 1],
            [5290, 0.93, "enter"],
            [5700, 1, "settle"],
            [6120, 1],
            [6330, 0.9, "soft"],
            [6560, 1.06, "exit"],
            [7100, 1, "settle"],
        ],
    },
    props: [
        {
            id: "over",
            kind: "plane-behind",
            move: {
                ...flight([[260, -132, -10], [900, -20, -78, "sway"], [1500, 124, -104, "sway"]]),
                rot: [[260, -26], [900, -22, "sway"], [1500, 8, "sway"]],
                k: [[260, 0.3], [480, 0.9, "enter"], [1300, 0.9], [1500, 0.3, "exit"]],
                show: shown(260, 1500),
            },
        },
        {
            id: "back",
            kind: "plane-back",
            move: {
                ...flight([[2480, 124, -70], [2900, 60, -64, "linear"], [3280, -30, -72, "linear"], [3660, -134, -92, "soft"]]),
                rot: [[2480, -6], [3280, 4, "sway"], [3660, 16, "sway"]],
                k: [[2480, 0.3], [2660, 1.05, "enter"], [3460, 1], [3660, 0.3, "exit"]],
                show: shown(2480, 3660),
            },
        },
        {
            id: "landed",
            kind: "plane",
            anchor: "head",
            follow: 0,
            move: {
                ...flight([[4300, -128, -34], [4700, -90, -52, "sway"], [5200, 0, -11, "sway"], [6330, 0, -11], [6560, 12, -36, "exit"], [7050, 140, -70, "rise"]]),
                rot: [[4300, -14], [4750, 8, "sway"], [5200, 11, "sway"], [6330, 11], [6560, -20, "soft"], [7050, -14, "soft"]],
                k: [[4300, 0.3], [4520, 1, "enter"], [6850, 1], [7050, 0.2, "exit"]],
                show: shown(4300, 7050),
            },
        },
    ],
});

registerProp("ball", {
    layer: "front",
    box: [-21, -21, 21, 21],
    draw: () => `<circle class="mascot-warm" r="21"/><path class="mascot-line-paper" stroke-width="8" d="M-13 -9Q0 3 13 -9"/>`,
});

const TAPS = [1000, 1760, 2520] as const;
const HEAD_K = 0.88;
const RIDGE = 80 - 160 * HEAD_K - 21;

export const idleHeader = defineClip({
    id: "idle.header",
    state: "idle",
    weight: "uncommon",
    duration: 6300,
    faces: [
        [150, "hope", 200],
        [TAPS[0], "bright", 120],
        [TAPS[2] + 40, "notice", 100],
        [3500, "doubt", 200],
        [4500, "sheepish", 220],
        [5800, "hi", 260],
    ],
    gaze: [
        [150, 0, -17, 200],
        [TAPS[2] + 60, 10, -17, 140],
        [2900, 20, -6, 160],
        [3150, 19, 13, 140],
        [4350, 21, 9, 200],
        [4900, 0, 0, 220],
    ],
    blinks: [3560, 4920],
    autoBlink: false,
    move: {
        k: step(120, 1, HEAD_K, 5000),
        x: [[TAPS[2] - 200, 0], [TAPS[2], -10, "soft"], [3100, 8, "soft"], [4300, 8], [5000, 0, "soft"]],
        y: TAPS.flatMap((at): Key[] => [[at - 90, 0], [at, -10, "rise"], [at + 130, 0, "fall"]]),
        sy: TAPS.flatMap((at): Key[] => [[at - 300, 1], [at - 110, 0.87, "soft"], [at - 10, 1.08, "enter"], [at + 80, 0.92, "enter"], [at + 420, 1, "settle"]]),
        rot: [[TAPS[2] - 160, 0], [TAPS[2], 9, "soft"], [3150, 8, "sway"], [4300, 8], [4900, 0, "settle"]],
    },
    props: [
        {
            id: "ball",
            kind: "ball",
            move: {
                x: [[420, -14], [TAPS[0], 0, "linear"], [TAPS[1], 8, "linear"], [TAPS[2], 22, "linear"], [3220, 118, "linear"], [3900, 134, "soft"], [4300, 128, "sway"], [5000, 134, "soft"]],
                y: [
                    [420, -146],
                    [700, -146],
                    [TAPS[0], RIDGE - 8, "fall"],
                    [TAPS[0] + 380, -152, "rise"],
                    [TAPS[1], RIDGE - 8, "fall"],
                    [TAPS[1] + 380, -156, "rise"],
                    [TAPS[2], RIDGE - 8, "fall"],
                    [TAPS[2] + 260, -132, "rise"],
                    ...fall(TAPS[2] + 280, -132, 63, 46, 420),
                ],
                rot: [[420, 0], [TAPS[2], 90, "linear"], [3220, 260, "linear"], [3900, 330, "soft"], [4300, 316, "sway"]],
                k: [[420, 0], [660, 1, "spring"], [5000, 1], [5300, 0, "exit"]],
                stretch: TAPS.flatMap((at): Key[] => [[at - 80, 1.1], [at, 0.78, "enter"], [at + 140, 1.1, "soft"], [at + 330, 1, "soft"]]),
            },
        },
    ],
});

registerProp("butterfly", {
    layer: "front",
    box: [-34, -44, 34, 6],
    draw: () =>
        `<g data-part="wings"><path class="mascot-sky" d="M0 -14C-10 -46 -38 -46 -33 -24C-30 -14 -14 -12 0 -14C14 -12 30 -14 33 -24C38 -46 10 -46 0 -14Z"/><path class="mascot-warm" d="M0 -14C-16 -16 -28 -6 -20 2C-12 8 -3 -4 0 -14C3 -4 12 8 20 2C28 -6 16 -16 0 -14Z"/></g><path class="mascot-line-ink" stroke-width="8" d="M0 -24V-4"/>`,
    level: (node, value) => part(node, "wings")?.setAttribute("transform", `scale(${value.toFixed(3)} 1)`),
});

const PERCH = 2300;
const AWAY = 5300;
const flaps = (from: number, to: number, half: number): Key[] =>
    Array.from({ length: Math.floor((to - from) / half) }, (_, index): Key => [from + index * half, index % 2 ? 0.3 : 1, "sway"]);

export const idleButterfly = defineClip({
    id: "idle.butterfly",
    state: "idle",
    weight: "uncommon",
    duration: 7900,
    faces: [
        [200, "calm", 220],
        [PERCH, "notice", 120],
        [2700, { open: 1, arcL: 0, arcR: 0, size: 1.25, sizeL: 1, sizeR: 1, mw: 9, m1: 0, m2: 0, mx: 0, my: 22 }, 200],
        [AWAY + 350, "bright", 260],
        [6100, "serene", 200],
        [7000, "bright", 220],
        [7450, "hi", 260],
    ],
    gaze: [
        [200, 21, -10, 200],
        [900, 12, -17, 260],
        [1500, -12, -17, 300],
        [PERCH, 0, -18, 200],
        [3400, 16, 0, 90],
        [3900, -16, 0, 90],
        [4400, 0, -18, 140],
        [AWAY + 100, -12, -17, 220],
        [AWAY + 500, -21, -10, 260],
        [6200, 0, 3, 220],
        [7000, 0, 0, 220],
    ],
    blinks: [860],
    autoBlink: false,
    move: {
        k: step(200, 1, 0.9, 6700),
        rot: [[200, 0], [700, 5, "soft"], [1600, -5, "sway"], [PERCH, 0, "sway"]],
        sy: [[PERCH, 1], [PERCH + 70, 0.96, "enter"], [2700, 1.05, "soft"], [AWAY + 300, 1.05], [6100, 1.12, "soft"], [6500, 0.88, "soft"], [7200, 1, "settle"]],
        x: [[4450, 0], ...Array.from({ length: 8 }, (_, index): Key => [4500 + index * 60, index % 2 ? -1.6 : 1.6, "sway"]), [5000, 0, "sway"]],
    },
    props: [
        {
            id: "butterfly",
            kind: "butterfly",
            anchor: "head",
            follow: 0,
            move: {
                ...flight([[300, 118, 6], [900, 70, -58], [1400, -30, -36], [1800, -62, -62], [PERCH, 0, -2, "soft"], [AWAY, 0, -2], [AWAY + 300, -26, -60, "rise"], [AWAY + 650, -90, -40], [AWAY + 1100, -150, -70]]),
                rot: [[300, -20], [900, -24, "sway"], [1800, 14, "sway"], [PERCH, 4, "sway"], [AWAY, 4], [AWAY + 300, -22, "soft"]],
                k: [[300, 0], [520, 1.1, "enter"], [AWAY + 850, 1.1], [AWAY + 1100, 0, "exit"]],
                level: [...flaps(300, PERCH, 90), [PERCH, 1, "sway"], [3000, 1], [3200, 0.35, "sway"], [3500, 1, "sway"], [4300, 1], [4420, 0.3, "sway"], [4560, 1, "sway"], ...flaps(AWAY - 100, AWAY + 1100, 90)],
            },
        },
    ],
});

const DROOP = { open: 0.42, arcL: 0, arcR: 0, size: 1, sizeL: 1, sizeR: 1, mw: 17, m1: 8, m2: 8, mx: 0, my: 20 } as const;
const JOLT = 4300;

export const idleNodOff = defineClip({
    id: "idle.nod-off",
    state: "idle",
    weight: "uncommon",
    duration: 6900,
    faces: [
        [100, DROOP, 700],
        [1300, "asleep", 300],
        [1900, DROOP, 160],
        [2700, "asleep", 400],
        [JOLT, "notice", 60],
        [4900, "sheepish", 220],
        [6300, "hi", 260],
    ],
    gaze: [
        [200, 0, 5, 500],
        [1300, 4, 11, 400],
        [1850, 0, 2, 160],
        [2700, 8, 14, 700],
        [JOLT, 0, -4, 70],
        [4850, -18, 0, 160],
        [5300, 18, 0, 200],
        [5900, 0, 0, 200],
    ],
    blinks: [5000],
    autoBlink: false,
    move: {
        rot: [[600, 0], [1700, 9, "sway"], [1880, 1, "enter"], [2300, 0, "soft"], [2700, 0], [JOLT - 30, 21, "exit"], [JOLT + 130, -8, "enter"], [JOLT + 700, 0, "settle"]],
        sy: [[300, 1], [1650, 0.88, "sway"], [1880, 1.04, "enter"], [2400, 0.96, "soft"], [JOLT - 30, 0.8, "sway"], [JOLT + 110, 1.2, "enter"], [JOLT + 280, 0.92, "enter"], [JOLT + 800, 1, "settle"]],
        y: [[JOLT - 30, 0], [JOLT + 120, -24, "rise"], [JOLT + 260, 0, "fall"]],
        x: [[2700, 0], [JOLT - 30, 12, "exit"], [JOLT + 400, 0, "settle"]],
    },
});

export default [idleBubble, idleHiccup, idlePlane, idleHeader, idleButterfly, idleNodOff];
