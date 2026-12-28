import "./props";
import { defineClip, type Key, type PropUse } from "../clip";
import { registerProp } from "../props";
import { step } from "./kit";

export const searchingMagnifier = defineClip({
    id: "searching.magnifier",
    still: 1600,
    state: "searching",
    weight: "common",
    duration: 8900,
    loop: [1700, 7700],
    faces: [
        [60, "calm", 200],
        [700, "think", 240],
        [1460, "serious", 220],
        [4300, "doubt", 240],
        [5600, "notice", 200],
        [6250, "calm", 240],
        [7250, "serious", 240],
        [8000, "bright", 240],
        [8600, "hi", 260],
    ],
    gaze: [
        [60, 18, -2, 170],
        [900, 6, 2, 220],
        [2050, 13, 9, 260],
        [2900, 11, -7, 240],
        [3600, -9, 3, 300],
        [4400, -15, 10, 260],
        [5250, -13, -8, 260],
        [6350, 8, 4, 320],
        [7100, 6, 2, 220],
        [8000, 14, 0, 200],
        [8500, 0, 0, 220],
    ],
    blinks: [3560, 6330],
    autoBlink: false,
    move: {
        k: [[60, 1], [500, 0.94, "soft"], [8100, 0.94], [8600, 1, "soft"]],
        rot: [
            [120, 0],
            [520, 5, "soft"],
            [1200, 0, "settle"],
            [2060, 0],
            [2560, 7, "soft"],
            [3560, 6, "sway"],
            [4220, -5, "move"],
            [5250, -8, "sway"],
            [5620, -3, "soft"],
            [6330, -3],
            [7000, 0, "move"],
            [7960, 0],
            [8120, -4, "soft"],
            [8620, 0, "settle"],
        ],
        x: [
            [2060, 0],
            [2620, 8, "soft"],
            [3560, 8],
            [4240, -9, "move"],
            [6330, -9],
            [7040, 0, "move"],
        ],
        sy: [
            [160, 1],
            [330, 0.95, "soft"],
            [760, 1.02, "enter"],
            [980, 0.97, "soft"],
            [1350, 1, "settle"],
            [2060, 1],
            [2560, 0.93, "soft"],
            [2900, 0.94],
            [3260, 1.04, "soft"],
            [4300, 1.02, "soft"],
            [4720, 0.93, "soft"],
            [5250, 0.93],
            [5500, 1.09, "enter"],
            [6250, 1.06, "soft"],
            [6800, 1, "soft"],
        ],
    },
    props: [
        {
            id: "magnifier",
            kind: "magnifier",
            anchor: "face",
            follow: 5,
            move: {
                x: [
                    [220, 150],
                    [900, 34, "enter"],
                    [3640, 34],
                    [4400, -34, "sway"],
                    [6420, -34],
                    [7180, 34, "sway"],
                    [7760, 34],
                    [7920, 26, "soft"],
                    [8400, 165, "exit"],
                ],
                y: [
                    [220, 92],
                    [640, -22, "enter"],
                    [980, 0, "soft"],
                    [3640, 0],
                    [4010, 38, "sway"],
                    [4400, 0, "sway"],
                    [6420, 0],
                    [6790, 38, "sway"],
                    [7180, 0, "sway"],
                    [7900, 0],
                    [8400, 60, "exit"],
                ],
                rot: [
                    [220, 70],
                    [1050, 0, "spring"],
                    [3640, 0],
                    [4100, -13, "soft"],
                    [4680, 0, "settle"],
                    [6420, 0],
                    [6880, 13, "soft"],
                    [7460, 0, "settle"],
                    [7900, 0],
                    [8400, 50, "exit"],
                ],
                k: [[220, 0], [520, 0.92, "enter"], [8060, 0.92], [8400, 0, "exit"]],
            },
        },
    ],
});

registerProp("beam", {
    layer: "front",
    leave: "fade",
    box: [0, -38, 134, 38],
    draw: () => `<path class="mascot-beam" d="M0 -8L124 -38Q134 0 124 38L0 8Z"/>`,
});

registerProp("headlamp", {
    layer: "front",
    box: [-30, -21, 23, 21],
    draw: () =>
        `<rect class="mascot-ink" x="-30" y="-17" width="38" height="34" rx="10"/><path class="mascot-shade" d="M4 -17L17 -21Q23 -21 23 -15V15Q23 21 17 21L4 17Z"/><rect class="mascot-lit" x="15" y="-14" width="8" height="28" rx="4"/>`,
});

registerProp("paper", {
    layer: "front",
    box: [-28, -34, 28, 34],
    draw: () =>
        `<rect class="mascot-paper" x="-28" y="-34" width="56" height="68" rx="8"/><path class="mascot-line-sky" stroke-width="9" d="M-13 -15H13M-13 3H13M-13 20H2"/>`,
});

const SWEEP: readonly Key[] = [
    [1250, -36],
    [2100, -12, "sway"],
    [2500, -12],
    [3300, -44, "sway"],
    [3650, -44],
    [4350, 20, "move"],
    [4700, 20],
];

export const searchingLamp = defineClip({
    id: "searching.lamp",
    still: 1700,
    state: "searching",
    weight: "common",
    duration: 7400,
    faces: [
        [60, "notice", 180],
        [620, "effort", 90],
        [1000, "serious", 200],
        [2500, "think", 220],
        [4480, "notice", 140],
        [5050, "cheer", 200],
        [5900, "bright", 220],
        [6900, "hi", 280],
    ],
    gaze: [
        [60, 0, -16, 180],
        [640, 0, 2, 90],
        [1150, 15, -14, 200],
        [2050, 17, -4, 300],
        [2550, 13, -16, 300],
        [3600, 17, 11, 260],
        [5050, 15, 6, 200],
        [6350, 0, 0, 220],
    ],
    blinks: [2080, 3560],
    autoBlink: false,
    move: {
        k: step(100, 1, 0.78, 6250),
        x: [
            [100, 0],
            [560, -58, "soft"],
            [3640, -58],
            [4300, -50, "move"],
            [5900, -58, "soft"],
            [6250, -58],
            [6730, 0, "soft"],
        ],
        rot: [
            [1000, 0],
            [1300, -8, "soft"],
            [2100, 0, "sway"],
            [3300, -10, "sway"],
            [3650, -10],
            [4350, 9, "move"],
            [4750, 9],
            [5100, -4, "soft"],
            [5500, 5, "sway"],
            [6000, 0, "sway"],
        ],
        y: [[4480, 0], [4620, -15, "rise"], [4760, 0, "fall"]],
        sy: [
            [100, 1],
            [300, 1.05, "soft"],
            [660, 1.05],
            [740, 0.84, "enter"],
            [1150, 1, "settle"],
            [2100, 0.97, "sway"],
            [3300, 1.06, "sway"],
            [4200, 0.93, "sway"],
            [4470, 0.92],
            [4600, 1.1, "enter"],
            [4820, 0.9, "enter"],
            [5300, 1, "settle"],
        ],
    },
    props: [
        {
            id: "find",
            kind: "paper",
            move: {
                x: [[4380, 110], [6400, 110]],
                y: [[4380, 74], [4560, 34, "rise"], [4760, 52, "fall"], [6000, 52], [6140, 44, "rise"], [6360, 84, "fall"]],
                rot: [[4380, -20], [4760, 6, "spring"], [6000, 6], [6360, 30, "soft"]],
                k: [[4380, 0], [4600, 1, "enter"], [6120, 1], [6360, 0, "exit"]],
            },
        },
        {
            id: "beam",
            kind: "beam",
            anchor: "face",
            follow: 0,
            move: {
                x: [[1150, 26]],
                y: [[1150, -44]],
                rot: SWEEP,
                k: [[1150, 0], [1240, 1.12, "enter"], [1330, 0.94, "soft"], [1420, 1.12, "soft"], [5700, 1.12], [5800, 0, "exit"]],
            },
        },
        {
            id: "lamp",
            kind: "headlamp",
            anchor: "face",
            follow: 0,
            move: {
                x: [[260, 6], [6400, 6]],
                y: [[260, -146], [660, -44, "fall"], [780, -56, "rise"], [900, -44, "fall"], [5860, -44], [6040, -76, "rise"], [6300, -20, "fall"]],
                rot: [[260, 50], [660, 0, "soft"], [1150, 0], ...SWEEP.map(([at, angle, ease]): Key => [at, angle * 0.55, ease]), [5300, 0, "soft"]],
                k: [[260, 0], [460, 1.12, "enter"], [6060, 1.12], [6300, 0, "exit"]],
            },
        },
    ],
});

registerProp("drawer", {
    layer: "front",
    box: [-62, -44, 62, 0],
    draw: () =>
        `<rect class="mascot-shade" x="-62" y="-44" width="124" height="44" rx="9"/><rect class="mascot-paper" x="-17" y="-29" width="34" height="13" rx="5"/>`,
});

for (const tone of ["main", "sky", "warm", "paper"]) {
    registerProp(`card-${tone}`, {
        layer: "front",
        box: [-25, -72, 25, 0],
        draw: () => `<path class="mascot-${tone}" d="M-17 -72H-2Q3 -72 4 -66L5 -62H18Q25 -62 25 -55V0H-25V-64Q-25 -72 -17 -72Z"/>`,
    });
}

const CARDS = [
    { tone: "main", x: 54 },
    { tone: "sky", x: 72 },
    { tone: "main", x: 90 },
    { tone: "warm", x: 108 },
    { tone: "main", x: 126 },
] as const;
const FLOOR = 90;
const CARD_REST = FLOOR - 14;
const PICK = 4;
const PICKED = 4100;
const RIPPLES = [1200, 2050, 2900];

const cards: PropUse[] = CARDS.map(({ tone, x }, index) => {
    const picked = index === PICK - 1;
    const rest = CARD_REST - index * 1.5;
    return {
        id: `card-${index}`,
        kind: `card-${tone}`,
        move: {
            x: picked
                ? [[300, 92], [660, x, "enter"], [PICKED + 20, x], [PICKED + 330, 92, "soft"], [6100, 92]]
                : [[300, 92], [660, x, "enter"], [6100, x], [6420, 92, "exit"]],
            y: [
                [300, 150],
                [660, rest, "enter"],
                ...RIPPLES.flatMap((at, round): Key[] => {
                    const start = at + (round === 1 ? 4 - index : index) * 85;
                    return [[start, rest], [start + 130, rest - 27, "rise"], [start + 270, rest, "fall"]];
                }),
                ...(picked
                    ? ([[PICKED, rest], [PICKED + 260, -36, "rise"], [PICKED + 520, 6, "fall"], [PICKED + 760, -2, "soft"], [5750, -2], [6060, rest, "fall"]] as Key[])
                    : []),
                [6120, rest],
                [6420, 150, "exit"],
            ],
            rot: [
                ...RIPPLES.flatMap((at, round): Key[] => {
                    const start = at + (round === 1 ? 4 - index : index) * 85;
                    return [[start, 0], [start + 130, round === 1 ? -7 : 7, "soft"], [start + 330, 0, "soft"]];
                }),
                ...(picked
                    ? ([[PICKED, 0], [PICKED + 260, -14, "soft"], [PICKED + 560, 8, "soft"], [PICKED + 1000, 0, "settle"]] as Key[])
                    : []),
            ],
            k: [[300, 0.6], [600, 1, "enter"], ...(picked ? ([[PICKED, 1], [PICKED + 300, 1.12, "soft"], [5750, 1.12], [6000, 1, "soft"]] as Key[]) : []), [6200, 1], [6420, 0.5, "soft"]],
            show: [[290, 0], [300, 1, "hold"], [6410, 1], [6420, 0, "hold"]],
        },
    };
});

export const searchingFiles = defineClip({
    id: "searching.files",
    still: 1500,
    state: "searching",
    weight: "common",
    duration: 7300,
    faces: [
        [60, "calm", 220],
        [1080, "serious", 200],
        [PICKED + 30, "notice", 130],
        [4900, "show", 220],
        [6700, "hi", 280],
    ],
    gaze: [
        [200, 15, 8, 200],
        [1150, 9, 10, 160],
        [1300, 21, 9, 420],
        [2050, 21, 9, 100],
        [2200, 9, 10, 420],
        [2900, 9, 10, 100],
        [3050, 21, 9, 420],
        [PICKED + 40, 17, -14, 200],
        [PICKED + 520, 16, -3, 220],
        [6000, 16, 9, 220],
        [6550, 0, 0, 220],
    ],
    blinks: [1100, 3700, 5600],
    autoBlink: false,
    move: {
        k: step(100, 1, 0.76, 6250),
        x: [
            [100, 0],
            [560, -62, "soft"],
            [980, -62],
            [1090, -70, "soft"],
            [1200, -52, "exit"],
            [1520, -62, "soft"],
            [PICKED, -62],
            [PICKED + 220, -72, "enter"],
            [4900, -58, "soft"],
            [6250, -58],
            [6730, 0, "soft"],
        ],
        rot: [
            [980, 0],
            [1090, -6, "soft"],
            [1210, 9, "exit"],
            [1600, 3, "soft"],
            [PICKED, 3],
            [PICKED + 200, -9, "enter"],
            [4950, 4, "soft"],
            [6300, 0, "soft"],
        ],
        sy: [
            [980, 1],
            [1100, 0.93, "soft"],
            [1230, 1.05, "enter"],
            [1650, 1, "settle"],
            [PICKED - 20, 1],
            [PICKED + 160, 1.12, "enter"],
            [4700, 1, "settle"],
            [5200, 1],
            [5380, 0.93, "soft"],
            [5720, 1, "settle"],
        ],
        dy: [[5180, 0], [5360, 8, "soft"], [5640, 0, "settle"]],
    },
    props: [
        ...cards,
        {
            id: "drawer",
            kind: "drawer",
            move: {
                x: [[240, 90], [1180, 90], [1260, 96, "enter"], [1500, 90, "settle"], [6400, 90]],
                y: [[240, 150], [620, FLOOR, "enter"], [6140, FLOOR], [6420, 150, "exit"]],
                k: [[240, 0.6], [560, 1, "enter"], [6200, 1], [6420, 0.6, "soft"]],
                stretch: [[560, 1.1], [660, 0.88, "enter"], [1000, 1, "settle"]],
                show: [[230, 0], [240, 1, "hold"], [6410, 1], [6420, 0, "hold"]],
            },
        },
    ],
});

export default [searchingMagnifier, searchingLamp, searchingFiles];
