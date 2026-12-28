import { defineClip, type Key } from "../clip";
import { registerProp } from "../props";

registerProp("nightcap", {
    layer: "front",
    box: [-56, -56, 104, 62],
    draw: () =>
        `<path class="mascot-sky" d="M-54 15C-54 -24 -28 -54 8 -54C46 -54 72 -32 84 0C92 22 97 40 102 58Q104 63 98 60C82 51 68 38 58 20C54 12 51 11 47 14C16 2 -20 2 -54 15Z"/><path class="mascot-line-paper" stroke-width="10" d="M4 -46Q-6 -24 -6 -2M44 -42Q30 -22 28 0M75 -8Q68 0 66 14"/>`,
});

registerProp("snore", {
    layer: "front",
    leave: "fade",
    box: [0, -18, 48, 32],
    draw: () => `<path class="mascot-drop" d="M0 0L18 -10V22Z"/><circle class="mascot-drop" cx="25" cy="7" r="23"/><path fill="none" stroke="#fff" stroke-width="6" stroke-linecap="round" d="M13 1Q16 -7 24 -8"/>`,
});

registerProp("burst", {
    layer: "front",
    leave: "fade",
    box: [-42, -42, 42, 42],
    draw: () => `<path class="mascot-line-sky" stroke-width="9" d="M0 -26V-36M23 -13L32 -18M23 13L32 18M0 26V36M-23 13L-32 18M-23 -13L-32 -18"/>`,
});

const SNUG = 0.88;
const SLUMBER = 3400;
const BREATH = 4400;
const BREATHS = 4;
const ASLEEP_MS = SLUMBER + BREATH * BREATHS + 200;
const REST = { sy: 0.9, rot: 5, x: 0, snore: 0.45 } as const;
const breaths = (low: number, high: number): Key[] =>
    Array.from({ length: BREATHS }, (_, index): Key[] => [
        [SLUMBER + index * BREATH + 1900, high, "sway"],
        [SLUMBER + (index + 1) * BREATH, low, "sway"],
    ]).flat();

const CAP = { x: -6, y: 10, rot: -7 } as const;
const SNORE = { x: 13, y: 37 } as const;

export const asleepNap = defineClip({
    id: "asleep.nap",
    still: ASLEEP_MS,
    state: "asleep",
    weight: "common",
    duration: ASLEEP_MS,
    breathes: false,
    holds: true,
    autoBlink: false,
    faces: [
        [100, "yawn", 320],
        [1250, "calm", 260],
        [1700, { open: 0.3, arcL: 0, arcR: 0, size: 1, sizeL: 1, sizeR: 1, mw: 13, m1: 5, m2: 5, mx: 0, my: 20 }, 500],
        [2350, "notice", 90],
        [2750, "asleep", 420],
    ],
    gaze: [
        [100, 0, -6, 260],
        [1300, 0, 9, 500],
        [2350, 0, -12, 120],
        [2800, 0, 10, 420],
    ],
    move: {
        k: [[1200, 1], [2000, SNUG, "sway"]],
        sy: [
            [100, 1],
            [620, 1.12, "soft"],
            [1050, 1.1],
            [1900, 0.92, "sway"],
            [2330, 0.92],
            [2420, 0.84, "enter"],
            [2700, 1.02, "soft"],
            [SLUMBER, REST.sy, "sway"],
            ...breaths(REST.sy, 1),
        ],
        rot: [[1200, 0], [2100, 7, "sway"], [2380, -3, "enter"], [2800, -2], [SLUMBER, REST.rot, "sway"], ...breaths(REST.rot, 3.4)],
    },
    props: [
        {
            id: "cap",
            kind: "nightcap",
            anchor: "head",
            follow: 0,
            move: {
                x: [[1900, CAP.x]],
                y: [[1900, -62], [2330, CAP.y, "fall"], [2440, CAP.y - 9, "rise"], [2560, CAP.y, "fall"]],
                rot: [[1900, 26], [2330, CAP.rot, "soft"]],
                k: [[1900, 0], [2120, 1.06, "enter"]],
            },
        },
        {
            id: "snore",
            kind: "snore",
            anchor: "face",
            follow: 0,
            move: {
                x: [[SLUMBER, SNORE.x]],
                y: [[SLUMBER, SNORE.y]],
                k: [[SLUMBER, 0], ...breaths(REST.snore, 0.95)],
            },
        },
    ],
});

const POP = 330;

export const wakingPop = defineClip({
    id: "waking.pop",
    still: 2100,
    state: "waking",
    weight: "common",
    opens: "asleep",
    duration: 4300,
    autoBlink: false,
    faces: [
        [-10, "asleep", 1],
        [POP, "notice", 80],
        [1150, "calm", 200],
        [1500, "yawn", 260],
        [2500, "bright", 220],
        [3800, "hi", 260],
    ],
    gaze: [
        [-10, 0, 10, 1],
        [POP, 0, -8, 90],
        [900, -15, 0, 160],
        [1180, 15, 0, 200],
        [1500, 0, -5, 220],
        [2500, 0, 0, 220],
    ],
    blinks: [1120, 2700, 2900],
    move: {
        k: [[0, SNUG], [2520, SNUG], [2960, 1, "soft"]],
        sy: [
            [0, REST.sy],
            [POP - 20, 0.94, "sway"],
            [POP + 110, 1.13, "enter"],
            [POP + 330, 0.86, "soft"],
            [1200, 1, "settle"],
            [1500, 0.96, "soft"],
            [2050, 1.18, "soft"],
            [2350, 1.17],
            [2560, 0.88, "exit"],
            [3200, 1, "settle"],
        ],
        rot: [[0, REST.rot], [POP, REST.rot], [POP + 110, -4, "enter"], [900, 0, "settle"], [1500, 0], [2050, 6, "soft"], [2350, 6], [2560, 0, "soft"]],
        y: [[POP, 0], [POP + 150, -18, "rise"], [POP + 310, 0, "fall"]],
    },
    props: [
        {
            id: "cap",
            kind: "nightcap",
            anchor: "head",
            follow: 0,
            move: {
                x: [[0, CAP.x], [2580, CAP.x], [2880, 40, "soft"]],
                y: [[0, CAP.y], [POP + 60, CAP.y], [POP + 230, -8, "rise"], [POP + 440, CAP.y, "fall"], [2520, CAP.y], [2680, -14, "rise"], [2920, 40, "fall"]],
                rot: [[0, CAP.rot], [POP + 60, CAP.rot], [POP + 230, 8, "soft"], [POP + 460, CAP.rot, "soft"], [2520, CAP.rot], [2920, 70, "soft"]],
                k: [[0, 1.06], [2680, 1.06], [2920, 0, "exit"]],
            },
        },
        {
            id: "snore",
            kind: "snore",
            anchor: "face",
            follow: 0,
            move: {
                x: [[0, SNORE.x]],
                y: [[0, SNORE.y]],
                k: [[0, REST.snore], [POP - 30, 1.15, "soft"]],
                show: [[0, 1], [POP - 10, 1], [POP, 0, "hold"]],
            },
        },
        {
            id: "burst",
            kind: "burst",
            anchor: "face",
            follow: 0,
            move: {
                x: [[0, SNORE.x + 25]],
                y: [[0, SNORE.y + 7]],
                k: [[POP - 10, 0.5], [POP + 150, 1.05, "enter"]],
                show: [[POP - 10, 0], [POP, 1, "hold"], [POP + 190, 0, "hold"]],
            },
        },
    ],
});

export default [asleepNap, wakingPop];
