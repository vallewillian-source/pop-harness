import "./props";
import { defineClip, type Key, type PropUse } from "../clip";
import { EASES, clamp } from "../ease";
import { registerProp } from "../props";
import { part, step } from "./kit";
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
            ? [[240, 62], [FIRST - 60, rest, "soft"]]
            : [[240, 66], [600, 90, "soft"], [FIRST - 60, rest, "fall"]];
    const keys: Key[] = [...enter];
    for (const line of lines) {
        const start = FIRST + line * LINE;
        keys.push(...bake(start, start + 1340, 34, (time) => rest + scribblePoint(strokeAt(time - start))[axis]));
        if (line === lines.length - 1) {
            keys.push(
                axis === "x" ? [start + 1520, LEFT + 128, "soft"] : [start + 1520, BASE + 5, "soft"],
                axis === "x" ? [start + 1900, 62, "exit"] : [start + 1900, 66, "exit"],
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

registerProp("brick", {
    layer: "front",
    leave: "fade",
    box: (level) => [0, -27, Math.max(1, level), 0],
    draw: () => `<rect data-part="body" class="mascot-main" y="-27" width="0" height="27" rx="9"/>`,
    level: (node, value) => part(node, "body")?.setAttribute("width", Math.max(0, value).toFixed(1)),
});

const SHOVE = 900;
const BREAK = 1040;
const ROW = SHOVE * 3 + BREAK;
const SHOVE_START = 760;
const SHOVE_K = 0.76;
const EDGE = -160;
const HALF = 84;
const LENGTHS = [
    [34, 50, 28],
    [50, 32, 30],
] as const;

type Shove = { row: number; at: number; from: number; length: number; before: number; after: number };

const SHOVES: Shove[] = [0, 1, 2, 3].flatMap((row) => {
    let from = EDGE;
    let before = EDGE + HALF;
    return (LENGTHS[row % 2] as readonly number[]).map((length, index) => {
        const shove = { row, at: SHOVE_START + row * ROW + index * SHOVE, from, length, before, after: from + length + HALF + 2 };
        before = shove.after;
        from += length + 9;
        return shove;
    });
});

const breaks = [0, 1, 2, 3].map((row) => ({
    at: SHOVE_START + row * ROW + 3 * SHOVE,
    far: (SHOVES[row * 3 + 2] as Shove).after,
}));
const SHOVE_END = SHOVE_START + 4 * ROW;

const bricks = SHOVES.map(({ row, at, from, length }, index): PropUse => {
    const out = SHOVE_START + row * ROW + 3 * SHOVE + 470;
    return {
        id: `brick-${index}`,
        kind: "brick",
        move: {
            x: [[at, from], [at + 1, from, "linear"]],
            y: [[at, 91], [out, 91], [out + 70, 97, "soft"], [out + 260, 118, "exit"]],
            level: [[at + 60, 4], [at + 230, length + 5, "enter"], [at + 420, length, "soft"]],
            show: [[at + 50, 0], [at + 60, 1, "hold"], [out + 60, 1], [out + 250, 0, "soft"]],
        },
    };
});

export const writingShove = defineClip({
    id: "writing.shove",
    still: 2500,
    state: "writing",
    weight: "common",
    duration: SHOVE_END + 700,
    loop: [SHOVE_START + ROW - 100, SHOVE_START + 3 * ROW - 100],
    faces: [
        [80, "calm", 240],
        ...SHOVES.flatMap(({ at }): [number, "effort" | "bright", number][] => [
            [at - 120, "effort", 90],
            [at + 80, "bright", 130],
        ]),
        [SHOVE_END + 120, "hi", 260],
    ],
    gaze: [
        [60, -13, 9, 220],
        ...SHOVES.flatMap(({ at }): [number, number, number, number][] => [
            [at - 120, 0, 9, 90],
            [at + 160, -16, 10, 150],
        ]),
        ...breaks.map(({ at }): [number, number, number, number] => [at + 120, -19, 0, 170]),
        [SHOVE_END + 80, 0, 0, 220],
    ].sort((a, b) => (a[0] as number) - (b[0] as number)) as [number, number, number, number][],
    move: {
        k: [[40, 1], [540, SHOVE_K, "soft"], [SHOVE_END - 60, SHOVE_K], [SHOVE_END + 460, 1, "soft"]],
        x: [
            [40, 0],
            [560, EDGE + HALF, "soft"],
            ...SHOVES.flatMap(({ at, before, after }): Key[] => [
                [at + 70, before],
                [at + 250, after + 5, "enter"],
                [at + 460, after, "soft"],
            ]),
            ...breaks.flatMap(({ at, far }, index): Key[] => [
                [at + 200, far],
                [at + 540, index === 3 ? -40 : EDGE + HALF, "sway"],
            ]),
            [SHOVE_END + 460, 0, "soft"],
        ].sort((a, b) => (a[0] as number) - (b[0] as number)) as Key[],
        y: [
            ...SHOVES.flatMap(({ at }): Key[] => [
                [at + 60, 0],
                [at + 160, -13, "rise"],
                [at + 280, 0, "fall"],
            ]),
            ...breaks.flatMap(({ at }): Key[] => [
                [at + 200, 0],
                [at + 370, -46, "rise"],
                [at + 540, 0, "fall"],
            ]),
        ].sort((a, b) => (a[0] as number) - (b[0] as number)),
        rot: [
            ...SHOVES.flatMap(({ at }): Key[] => [
                [at + 60, 0],
                [at + 170, -13, "enter"],
                [at + 300, 6, "soft"],
                [at + 480, 0, "soft"],
            ]),
            ...breaks.flatMap(({ at }): Key[] => [
                [at + 40, 0],
                [at + 190, 8, "soft"],
                [at + 400, -14, "soft"],
                [at + 560, 3, "soft"],
                [at + 740, 0, "soft"],
            ]),
        ].sort((a, b) => (a[0] as number) - (b[0] as number)),
        sy: [
            ...SHOVES.flatMap(({ at }): Key[] => [
                [at - 130, 1],
                [at + 30, 0.8, "soft"],
                [at + 130, 1.14, "enter"],
                [at + 270, 1.02, "soft"],
                [at + 330, 0.92, "enter"],
                [at + 500, 1, "soft"],
            ]),
            ...breaks.flatMap(({ at }): Key[] => [
                [at + 30, 1],
                [at + 180, 0.82, "soft"],
                [at + 290, 1.14, "enter"],
                [at + 500, 1.06, "soft"],
                [at + 590, 0.8, "enter"],
                [at + 725, 1, "soft"],
            ]),
        ].sort((a, b) => (a[0] as number) - (b[0] as number)),
    },
    props: bricks,
});

registerProp("carriage", {
    layer: "back",
    box: [-54, -74, 54, 10],
    draw: (detailed) =>
        `<rect class="mascot-paper" x="-33" y="-74" width="66" height="76" rx="5"/><g class="mascot-line-ink" stroke-width="${detailed ? 6 : 9}"><path data-part="first"/><path data-part="second"/></g><rect class="mascot-main" x="-46" y="-10" width="92" height="20" rx="9"/><rect class="mascot-ink" x="-54" y="-7" width="13" height="14" rx="5"/><rect class="mascot-ink" x="41" y="-7" width="13" height="14" rx="5"/>`,
    level: (node, value) => {
        const line = (typed: number, y: number) => (typed < 0.2 ? "" : `M-22 ${y}h${(Math.min(6, typed) * 7.3).toFixed(1)}`);
        part(node, "first")?.setAttribute("d", line(value, value > 6 ? -44 : -26));
        part(node, "second")?.setAttribute("d", line(value - 6, -26));
    },
});

registerProp("typewriter", {
    layer: "front",
    box: [-60, -44, 60, 0],
    draw: () =>
        `<path class="mascot-shade" d="M-46 -44H46Q52 -44 54 -38L60 -8Q60 0 52 0H-52Q-60 0 -60 -8L-54 -38Q-52 -44 -46 -44Z"/><path class="mascot-line-paper" stroke-width="9" d="M-32 -29h.1M-11 -29h.1M11 -29h.1M32 -29h.1M-40 -13h.1M40 -13h.1M-18 -13H18"/>`,
});

const TYPED = [0, 210, 370, 590, 750, 930];
const LINES = [1100, 3500];
const taps = LINES.flatMap((line) => TYPED.map((at) => line + at));
const DESK = 90;

export const writingTypewriter = defineClip({
    id: "writing.typewriter",
    still: 2000,
    state: "writing",
    weight: "common",
    duration: 6900,
    faces: [
        [80, "calm", 240],
        [900, "read", 220],
        ...LINES.flatMap((line): [number, "notice" | "effort" | "show" | "read", number][] => [
            [line + 1080, "notice", 120],
            [line + 1420, "effort", 120],
            [line + 1760, line === LINES[0] ? "read" : "show", 220],
        ]),
        [6350, "hi", 280],
    ],
    gaze: [
        [100, 15, 6, 200],
        ...LINES.flatMap((line): [number, number, number, number][] => [
            [line - 60, 12, 5, 180],
            [line + 500, 16, 3, 260],
            [line + 1070, 17, -8, 110],
            [line + 1400, 15, 0, 140],
        ]),
        [5500, 12, -4, 220],
        [6200, 0, 0, 220],
    ],
    blinks: [1060, 3440, 5480],
    autoBlink: false,
    move: {
        k: step(100, 1, 0.78, 5800),
        x: [
            [100, 0],
            [560, -64, "soft"],
            ...LINES.flatMap((line): Key[] => [
                [line + 1160, -64],
                [line + 1420, -76, "soft"],
                [line + 1530, -52, "exit"],
                [line + 1720, -20, "enter"],
                [line + 2130, -64, "soft"],
            ]),
            [5800, -64],
            [6280, 0, "soft"],
        ],
        rot: LINES.flatMap((line): Key[] => [
            [line + 1160, 0],
            [line + 1420, -7, "soft"],
            [line + 1530, 12, "exit"],
            [line + 1720, 15, "soft"],
            [line + 2180, 0, "settle"],
        ]),
        tail: taps.flatMap((at): Key[] => [
            [at - 60, 0],
            [at - 10, -20, "soft"],
            [at + 40, 9, "exit"],
            [at + 95, 0, "soft"],
        ]),
        sy: [
            ...taps.flatMap((at): Key[] => [
                [at - 50, 1],
                [at + 30, 0.955, "enter"],
                [at + 100, 1, "soft"],
            ]),
            ...LINES.flatMap((line): Key[] => [
                [line + 1090, 1],
                [line + 1190, 1.08, "enter"],
                [line + 1420, 0.92, "soft"],
                [line + 1540, 1.08, "enter"],
                [line + 1720, 0.94, "soft"],
                [line + 2200, 1, "settle"],
            ]),
        ].sort((a, b) => (a[0] as number) - (b[0] as number)) as Key[],
    },
    props: [
        {
            id: "carriage",
            kind: "carriage",
            move: {
                x: [
                    [320, 90],
                    [860, 107, "soft"],
                    ...LINES.flatMap((line): Key[] => [
                        ...TYPED.flatMap((at, index): Key[] => [
                            [line + at, 107 - index * 6.5],
                            [line + at + 70, 107 - (index + 1) * 6.5, "enter"],
                        ]),
                        [line + 1540, 68],
                        [line + 1730, 108, "enter"],
                        [line + 1850, 107, "soft"],
                    ]),
                ],
                y: [
                    [320, 150],
                    [760, DESK - 52, "enter"],
                    ...taps.flatMap((at): Key[] => [[at + 10, DESK - 52], [at + 50, DESK - 55, "enter"], [at + 110, DESK - 52, "soft"]]),
                    [5700, DESK - 52],
                    [5860, DESK - 62, "rise"],
                    [6180, 146, "fall"],
                ],
                k: [[320, 0], [640, 1, "enter"], [5860, 1], [6180, 0, "exit"]],
                level: [
                    ...taps.flatMap((at, index): Key[] => [[at + 20, index], [at + 70, index + 1, "enter"]]),
                ],
            },
        },
        {
            id: "typewriter",
            kind: "typewriter",
            move: {
                x: [[260, 90], [6300, 90]],
                y: [[260, 150], [700, DESK, "enter"], [5760, DESK], [5900, DESK - 8, "rise"], [6200, 150, "fall"]],
                k: [[260, 0], [600, 1, "enter"], [5900, 1], [6200, 0, "exit"]],
                stretch: [[600, 1.08], [720, 0.88, "enter"], [1080, 1, "settle"], ...LINES.flatMap((line): Key[] => [[line + 1060, 1], [line + 1130, 1.08, "enter"], [line + 1500, 1, "settle"]])],
            },
        },
    ],
});

const SPEECH = [
    { at: 900, x: 36, y: -44, length: 48 },
    { at: 1420, x: 102, y: -44, length: 34 },
    { at: 2060, x: 36, y: -8, length: 30 },
    { at: 2590, x: 84, y: -8, length: 56 },
    { at: 3240, x: 36, y: 28, length: 62 },
    { at: 3790, x: 116, y: 28, length: 22 },
];
const HUSH = 5000;

export const writingDictation = defineClip({
    id: "writing.dictation",
    still: 3000,
    state: "writing",
    weight: "common",
    duration: 6500,
    faces: [
        [80, "calm", 220],
        ...SPEECH.flatMap(({ at }): [number, "talk" | "munch", number][] => [
            [at - 40, "talk", 90],
            [at + 230, "munch", 120],
        ]),
        [4400, "bright", 220],
        [5980, "hi", 260],
    ],
    gaze: [
        [120, 15, -7, 220],
        ...SPEECH.map(({ at, x, y }): [number, number, number, number] => [at + 90, 8 + x / 14, -4 + y / 6, 200]),
        [4400, 12, -6, 220],
        [HUSH + 100, 16, 8, 220],
        [5850, 0, 0, 220],
    ],
    blinks: [1990, 3160, 4370],
    autoBlink: false,
    move: {
        k: step(100, 1, 0.84, 5350),
        x: [
            [100, 0],
            [560, -75, "soft"],
            ...SPEECH.flatMap(({ at }): Key[] => [
                [at - 30, -75],
                [at + 60, -66, "enter"],
                [at + 330, -75, "soft"],
            ]),
            [5350, -75],
            [5840, 0, "soft"],
        ],
        rot: [
            [300, 0],
            [700, -5, "soft"],
            ...SPEECH.flatMap(({ at }, index): Key[] => [
                [at - 30, -5],
                [at + 70, 5, "enter"],
                [at + 340, index === 5 ? 0 : -5, "soft"],
            ]),
        ],
        sy: SPEECH.flatMap(({ at }): Key[] => [
            [at - 170, 1],
            [at - 30, 0.93, "soft"],
            [at + 80, 1.08, "enter"],
            [at + 330, 1, "soft"],
        ]),
    },
    props: SPEECH.map(({ at, x, y, length }, index): PropUse => ({
        id: `said-${index}`,
        kind: "word",
        move: {
            x: [[at, -56], [at + 170, 24, "soft"], [at + 400, x, "soft"], [at + 480, x + 5, "soft"], [at + 640, x, "soft"]],
            y: [[at, 38], [at + 150, 26, "soft"], [at + 290, y - 30, "rise"], [at + 410, y, "fall"], [at + 500, y - 6, "rise"], [at + 600, y, "fall"], [HUSH + index * 45, y], [HUSH + 340 + index * 45, y + 66, "exit"]],
            rot: [[at, 0], [at + 200, -28, "soft"], [at + 410, 0, "soft"], [HUSH + index * 45, 0], [HUSH + 340 + index * 45, index % 2 ? 24 : -20, "soft"]],
            level: [[at, 6], [at + 170, 20, "soft"], [at + 460, length, "enter"]],
            show: [[at - 10, 0], [at, 1, "hold"], [HUSH + 120 + index * 45, 1], [HUSH + 330 + index * 45, 0, "soft"]],
        },
    })),
});

export default [writingPencil, writingShove, writingTypewriter, writingDictation];
