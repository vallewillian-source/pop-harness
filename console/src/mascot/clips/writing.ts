import "./props";
import { defineClip, type Key, type PropUse } from "../clip";
import { EASES, clamp } from "../ease";
import { bake, scribblePoint } from "./shapes";

const LINE = 1900;
const FIRST = 900;
const LEFT = -70;
const BASE = 101;

const WORDS: [number, number, number, number][] = [
    [0, 380, 0, 0.3],
    [470, 900, 0.3, 0.68],
    [980, 1340, 0.68, 1],
];

function strokeAt(time: number): number {
    let progress = 0;
    for (const [from, to, start, end] of WORDS) {
        if (time < from) break;
        progress = start + (end - start) * EASES.sway(clamp((time - from) / (to - from)));
    }
    return progress;
}

const lines = [0, 1, 2];

function pencilKeys(axis: "x" | "y"): Key[] {
    const rest = axis === "x" ? LEFT : BASE;
    const enter: Key[] =
        axis === "x"
            ? [[240, 140], [FIRST - 60, rest, "soft"]]
            : [[240, 52], [600, 90, "soft"], [FIRST - 60, rest, "fall"]];
    const keys: Key[] = [...enter];
    for (const line of lines) {
        const start = FIRST + line * LINE;
        keys.push(...bake(start, start + 1340, 34, (time) => rest + scribblePoint(strokeAt(time - start))[axis]));
        if (line === lines.length - 1) {
            keys.push(
                axis === "x" ? [start + 1520, LEFT + 134, "soft"] : [start + 1520, BASE + 5, "soft"],
                axis === "x" ? [start + 1900, 150, "exit"] : [start + 1900, 20, "exit"],
            );
        } else if (axis === "x") {
            keys.push([start + 1420, LEFT + 132, "soft"], [start + 1840, rest, "move"]);
        } else {
            keys.push([start + 1420, BASE - 4, "soft"], [start + 1620, BASE - 13, "rise"], [start + 1840, rest, "fall"]);
        }
    }
    return keys;
}

const scribble = (id: string, turns: number[]): PropUse => {
    const level: Key[] = [[FIRST - 20, 0]];
    const show: Key[] = [[FIRST - 20, 1]];
    const x: Key[] = [[FIRST - 20, LEFT]];
    for (const turn of turns) {
        const start = FIRST + turn * LINE;
        level.push(...bake(start, start + 1340, 45, (time) => strokeAt(time - start)));
        show.push([start + 1440, 1], [start + 1760, 0, "soft"]);
        x.push([start + 1440, LEFT], [start + 1770, LEFT - 26, "exit"]);
        level.push([start + 1780, 1], [start + 1790, 0, "hold"]);
        show.push([start + 1790, 0], [start + 1800, 1, "hold"]);
        x.push([start + 1790, LEFT - 26], [start + 1800, LEFT, "hold"]);
    }
    return { id, kind: "scribble", move: { x, y: [[0, BASE]], level, show } };
};

const PENCIL_GAZE = lines.flatMap((line) => {
    const start = FIRST + line * LINE;
    return [
        [start - 40, -13, 11, 200],
        [start + 440, -3, 12, 320],
        [start + 940, 10, 11, 320],
        [start + 1480, -11, 9, 240],
    ] as [number, number, number, number][];
});

export const writingPencil = defineClip({
    id: "writing.pencil",
    still: 1600,
    state: "writing",
    weight: "common",
    duration: FIRST + 3 * LINE + 700,
    loop: [FIRST + LINE, FIRST + 2 * LINE],
    faces: [
        [120, "read", 260],
        [FIRST + 3 * LINE - 120, "bright", 260],
        [FIRST + 3 * LINE + 380, "hi", 260],
    ],
    gaze: [
        [60, 17, -4, 190],
        [420, 14, 6, 200],
        ...PENCIL_GAZE.slice(0, -1),
        [FIRST + 2 * LINE + 1560, 17, 2, 240],
        [FIRST + 3 * LINE + 260, 0, 0, 220],
    ],
    move: {
        k: [[40, 1], [460, 0.84, "soft"], [FIRST + 3 * LINE - 60, 0.84], [FIRST + 3 * LINE + 420, 1, "soft"]],
        y: [[40, 0], [460, -20, "soft"], [FIRST + 3 * LINE - 60, -20], [FIRST + 3 * LINE + 420, 0, "soft"]],
        rot: [
            [160, 0],
            [560, 5, "soft"],
            [860, -4, "soft"],
            ...lines.flatMap((line): Key[] => {
                const start = FIRST + line * LINE;
                return [
                    [start + 60, -4],
                    [start + 1400, 5, "sway"],
                    ...(line === 2 ? [] : [[start + 1500, 6, "soft"] as Key, [start + 1880, -4, "move"] as Key]),
                ];
            }),
            [FIRST + 3 * LINE + 200, 0, "settle"],
        ],
        sy: [
            [80, 1],
            [240, 0.95, "soft"],
            [760, 1, "settle"],
            ...lines.flatMap((line): Key[] => {
                const start = FIRST + line * LINE;
                return [
                    [start + 1380, 1],
                    [start + 1500, 0.955, "soft"],
                    [start + 1880, 1, "settle"],
                ];
            }),
        ],
    },
    props: [
        scribble("ink", [0, 1, 2]),
        {
            id: "pencil",
            kind: "pencil",
            move: {
                x: pencilKeys("x"),
                y: pencilKeys("y"),
                rot: [
                    [240, 100],
                    [FIRST - 60, 45, "spring"],
                    ...lines.flatMap((line): Key[] => {
                        const start = FIRST + line * LINE;
                        return [
                            [start, 45],
                            [start + 380, 50, "sway"],
                            [start + 470, 46, "soft"],
                            [start + 900, 52, "sway"],
                            [start + 980, 48, "soft"],
                            [start + 1340, 54, "sway"],
                            ...(line === 2
                                ? [[start + 1900, 110, "exit"] as Key]
                                : [[start + 1560, 61, "soft"] as Key, [start + 1880, 45, "settle"] as Key]),
                        ];
                    }),
                ],
                k: [
                    [240, 0],
                    [500, 0.74, "enter"],
                    [FIRST + 2 * LINE + 1560, 0.74],
                    [FIRST + 2 * LINE + 1900, 0, "exit"],
                ],
            },
        },
    ],
});

const BEAT = 380;
const START = 700;
const WORDS_IN_LINE = [
    [30, 40, 18, 28],
    [18, 34, 42, 22],
] as const;
const ROW = BEAT * 5;

function rowWords(row: number): PropUse[] {
    const lengths = WORDS_IN_LINE[row % 2] as readonly number[];
    let x = -74;
    return lengths.map((length, index) => {
        const from = x;
        x += length + 17;
        const keysX: Key[] = [];
        const level: Key[] = [];
        const show: Key[] = [];
        for (const cycle of [0, 1]) {
            const start = START + (cycle * 2 + row) * ROW;
            const at = start + index * BEAT + 50;
            const leave = start + 4 * BEAT + 60 + (3 - index) * 22;
            keysX.push([at, from], [leave, from], [leave + 280, from - 44, "exit"], [leave + 300, from, "hold"]);
            level.push([at, 0], [at + 190, length, "enter"], [leave + 290, length], [leave + 300, 0, "hold"]);
            show.push([at - 4, 0], [at, 1, "hold"], [leave + 70, 1], [leave + 280, 0, "soft"]);
        }
        return { id: `row-${row}-${index}`, kind: "word", move: { x: keysX, y: [[0, 101]], level, show } };
    });
}

const beats = Array.from({ length: 20 }, (_, index) => index);

export const writingRhythm = defineClip({
    id: "writing.rhythm",
    still: 2000,
    state: "writing",
    weight: "common",
    duration: START + 4 * ROW + 700,
    loop: [START + ROW - 40, START + 3 * ROW - 40],
    faces: [
        [80, "calm", 260],
        [START + 4 * BEAT, "bright", 180],
        [START + ROW + BEAT, "serene", 200],
        [START + ROW + 4 * BEAT, "calm", 200],
        [START + 2 * ROW + 4 * BEAT, "bright", 180],
        [START + 3 * ROW + BEAT, "serene", 200],
        [START + 3 * ROW + 4 * BEAT, "calm", 200],
        [START + 4 * ROW + 160, "hi", 260],
    ],
    gaze: [
        [60, -10, 11, 220],
        ...[0, 1, 2, 3].flatMap((row): [number, number, number, number][] => {
            const start = START + row * ROW;
            return [
                [start + 200, -10, 11, 180],
                [start + BEAT * 2, 3, 11, 260],
                [start + BEAT * 3.4, 12, 9, 240],
                [start + BEAT * 4.4, -10, 11, 220],
            ];
        }),
        [START + 4 * ROW + 100, 0, 0, 220],
    ],
    move: {
        k: [[40, 1], [480, 0.86, "soft"], [START + 4 * ROW + 60, 0.86], [START + 4 * ROW + 560, 1, "soft"]],
        y: [
            [40, 0],
            [480, -14, "soft"],
            ...beats.flatMap((beat): Key[] => {
                const at = START + beat * BEAT;
                const jump = beat % 5 === 4 ? 15 : 5;
                return [
                    [at - 20, -14],
                    [at + 130, -14 - jump, "rise"],
                    [at + 280, -14, "fall"],
                ];
            }),
            [START + 4 * ROW + 60, -14],
            [START + 4 * ROW + 560, 0, "soft"],
        ],
        rot: [
            [160, 0],
            ...beats.flatMap((beat): Key[] => {
                const at = START + beat * BEAT;
                const target = beat % 5 === 4 ? -10 : beat % 2 === 0 ? 5.5 : -4.5;
                return [[at + 180, target, "soft"]];
            }),
            [START + 4 * ROW + 500, 0, "settle"],
        ],
        sy: [
            ...beats.flatMap((beat): Key[] => {
                const at = START + beat * BEAT;
                const deep = beat % 5 === 4 ? 0.88 : 0.945;
                return [
                    [at - 90, 1],
                    [at - 10, deep, "soft"],
                    [at + 130, 1.03, "enter"],
                    [at + 270, 0.965, "soft"],
                ];
            }),
            [START + 4 * ROW + 300, 1, "settle"],
        ],
    },
    props: [...rowWords(0), ...rowWords(1)],
});

export default [writingPencil, writingRhythm];
