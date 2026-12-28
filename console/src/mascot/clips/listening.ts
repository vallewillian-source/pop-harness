import "./props";
import { defineClip, type Key } from "../clip";

const nod = (at: number, depth: number): Key[] => [
    [at, 0],
    [at + 170, depth, "soft"],
    [at + 420, 0, "settle"],
];

export const listeningNod = defineClip({
    id: "listening.nod",
    still: 1500,
    state: "listening",
    weight: "common",
    duration: 8200,
    loop: [900, 7000],
    faces: [
        [60, "calm", 240],
        [2300, "hope", 240],
        [3300, "calm", 240],
        [7300, "hi", 280],
    ],
    gaze: [
        [60, 9, 12, 220],
        [2250, 6, 1, 200],
        [3250, -9, 12, 260],
        [6300, 9, 12, 260],
        [7300, 0, 0, 220],
    ],
    blinks: [2260, 3270, 5300, 6310],
    autoBlink: false,
    move: {
        rot: [
            [120, 0],
            [620, 9, "soft"],
            [3240, 9],
            [3780, -9, "move"],
            [6260, -9],
            [6820, 9, "move"],
            [7300, 9],
            [7900, 0, "settle"],
        ],
        x: [
            [120, 0],
            [620, 5, "soft"],
            [3240, 5],
            [3780, -5, "move"],
            [6260, -5],
            [6820, 5, "move"],
            [7300, 5],
            [7900, 0, "settle"],
        ],
        dy: [...nod(1200, 9), ...nod(1720, 7), ...nod(4300, 9), ...nod(4820, 7)],
        sy: [
            [1160, 1],
            [1360, 0.92, "soft"],
            [1620, 1, "settle"],
            [1680, 1],
            [1880, 0.945, "soft"],
            [2180, 1, "settle"],
            [2260, 1],
            [2480, 1.05, "enter"],
            [3200, 1, "soft"],
            [4260, 1],
            [4460, 0.92, "soft"],
            [4720, 1, "settle"],
            [4780, 1],
            [4980, 0.945, "soft"],
            [5280, 1, "settle"],
        ],
    },
});

const line = (at: number): [number, number, number, number][] => [
    [at, -15, 14, 170],
    [at + 260, -5, 15, 130],
    [at + 480, 5, 15, 130],
    [at + 700, 15, 14, 130],
];

const TAPS = Array.from({ length: 12 }, (_, index) => 900 + index * 320);

export const listeningTap = defineClip({
    id: "listening.tap",
    still: 1000,
    state: "listening",
    weight: "common",
    duration: 6400,
    faces: [
        [60, "calm", 220],
        [820, "serene", 200],
        [2800, "wink", 180],
        [3700, "serene", 180],
        [4900, "bright", 200],
        [5900, "hi", 260],
    ],
    gaze: [
        [60, 10, 12, 200],
        [820, 0, 4, 200],
        [2800, 12, 11, 180],
        [3700, 0, 4, 180],
        [4900, 0, 0, 200],
    ],
    blinks: [5850],
    autoBlink: false,
    move: {
        dy: [[860, 0], ...TAPS.flatMap((at, index): Key[] => [[at + 70, index % 4 === 3 ? 7 : 4, "enter"], [at + 280, 0, "soft"]])],
        sy: [[860, 1], ...TAPS.flatMap((at, index): Key[] => [[at + 70, index % 4 === 3 ? 0.92 : 0.96, "enter"], [at + 280, 1.01, "soft"]]), [5200, 1, "soft"]],
        rot: [[860, 0], ...TAPS.map((at, index): Key => [at + 280, Math.floor(index / 2) % 2 ? 5 : -5, "sway"]), [5300, 0, "sway"]],
    },
});

export const listeningPeek = defineClip({
    id: "listening.peek",
    still: 1700,
    state: "listening",
    weight: "common",
    duration: 6600,
    faces: [
        [60, "notice", 200],
        [900, "read", 240],
        [4100, "show", 240],
        [5900, "hi", 280],
    ],
    gaze: [
        [60, 0, 9, 180],
        ...line(1000),
        ...line(2050),
        ...line(3100),
        [4100, 2, 0, 200],
        [5800, 0, 0, 220],
    ],
    blinks: [1980, 4080],
    autoBlink: false,
    move: {
        sy: [
            [80, 1],
            [280, 0.88, "soft"],
            [640, 1.2, "enter"],
            [1000, 1.16, "soft"],
            [3900, 1.16, "soft"],
            [4180, 0.9, "fall"],
            [4900, 1, "settle"],
        ],
        rot: [
            [520, 0],
            [1000, 11, "soft"],
            [1960, 13, "sway"],
            [3000, 11, "sway"],
            [3900, 13, "sway"],
            [4300, -4, "soft"],
            [5000, 0, "settle"],
        ],
        skew: [[520, 0], [1000, -6, "soft"], [3900, -6], [4300, 0, "soft"]],
        x: [[520, 0], [1000, -10, "soft"], [3900, -10], [4300, 0, "soft"]],
        dy: [[4500, 0], [4680, 8, "soft"], [4940, 0, "settle"], [5000, 0], [5180, 6, "soft"], [5500, 0, "settle"]],
    },
});

export default [listeningNod, listeningPeek, listeningTap];
