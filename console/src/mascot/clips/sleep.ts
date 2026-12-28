import { defineClip, type Key } from "../clip";
import { registerProp } from "../props";

registerProp("nightcap", {
    layer: "front",
    box: [-54, -62, 84, 16],
    draw: () =>
        `<path class="mascot-sky" d="M-44 4C-42 -36 -14 -62 20 -58C50 -54 68 -34 74 -8C62 -14 48 -12 44 4Z"/><rect class="mascot-paper" x="-54" y="-8" width="108" height="24" rx="12"/><circle class="mascot-paper" cx="69" cy="-4" r="15"/>`,
});

registerProp("snore", {
    layer: "front",
    leave: "fade",
    box: [0, -52, 52, 0],
    draw: () => `<circle class="mascot-drop" cx="26" cy="-26" r="26"/><path fill="none" stroke="#fff" stroke-width="7" stroke-linecap="round" d="M12 -32Q15 -41 24 -43"/>`,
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
const REST = { sy: 0.9, rot: 5, x: 0, snore: 0.62 } as const;
const breaths = (low: number, high: number): Key[] =>
    Array.from({ length: BREATHS }, (_, index): Key[] => [
        [SLUMBER + index * BREATH + 1900, high, "sway"],
        [SLUMBER + (index + 1) * BREATH, low, "sway"],
    ]).flat();

const CAP = { x: -6, y: 10, rot: -7 } as const;
const SNORE = { x: 26, y: 44 } as const;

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
                k: [[SLUMBER, 0], ...breaths(REST.snore, 1.25).map(([at, value, ease], index): Key => [at, index % 2 === 0 ? value - 0.3 : value, ease])],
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
                k: [[0, REST.snore], [POP - 30, 1.3, "soft"]],
                show: [[0, 1], [POP - 10, 1], [POP, 0, "hold"]],
            },
        },
        {
            id: "burst",
            kind: "burst",
            anchor: "face",
            follow: 0,
            move: {
                x: [[0, SNORE.x + 32]],
                y: [[0, SNORE.y - 32]],
                k: [[POP - 10, 0.5], [POP + 150, 1.05, "enter"]],
                show: [[POP - 10, 0], [POP, 1, "hold"], [POP + 190, 0, "hold"]],
            },
        },
    ],
});

export default [asleepNap, wakingPop];
