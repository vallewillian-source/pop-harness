import "./props";
import { defineClip, type Key } from "../clip";

const START = 2100;
const SWEEP = 860;
const LOOP = SWEEP * 4 + 700;

const rows = [0, 1].flatMap((page) =>
    [0, 1, 2, 3].map((row) => ({ at: START + page * LOOP + row * SWEEP, y: 1 + row * 3.4, short: row === 3 })),
);

const gaze = rows.flatMap(({ at, y, short }): [number, number, number, number][] => [
    [at, -13, y, 170],
    [at + 260, -4, y, 120],
    [at + 470, 5, y, 120],
    ...(short ? [] : [[at + 670, 13, y, 120] as [number, number, number, number]]),
]);

const END = START + 2 * LOOP;

const counter: Key[] = [[START - 60, 0]];
for (const { at } of rows) {
    counter.push(
        [at + 40, counter.length === 1 ? 0 : -7],
        [at + 210, 7, "soft"],
        [at + 300, 7],
        [at + 420, 2, "soft"],
        [at + 510, 2],
        [at + 630, -3, "soft"],
        [at + 710, -3],
        [at + 830, -7, "soft"],
    );
}
counter.push([END + 60, -7], [END + 260, 0, "soft"]);

export const readingGlasses = defineClip({
    id: "reading.glasses",
    still: 2080,
    state: "reading",
    weight: "common",
    duration: END + 1500,
    loop: [START + LOOP - 60, END - 60],
    faces: [
        [60, "notice", 200],
        [700, "effort", 80],
        [1080, "calm", 220],
        [START - 160, "read", 260],
        [START + 4 * SWEEP + 60, "calm", 200],
        [START + LOOP - 300, "read", 220],
        [START + LOOP + 4 * SWEEP + 60, "calm", 200],
        [END - 300, "read", 220],
        [END + 380, "bright", 240],
        [END + 1100, "hi", 260],
    ],
    gaze: [
        [60, 0, -16, 180],
        [720, 0, 3, 90],
        [1180, 0, -3, 220],
        ...gaze,
        [END + 60, 0, -4, 200],
        [END + 460, 0, -15, 200],
        [END + 1050, 0, 0, 220],
    ],
    blinks: [1250, START + 4 * SWEEP - 60, START + LOOP + 4 * SWEEP - 60],
    autoBlink: false,
    move: {
        sy: [
            [80, 1],
            [300, 1.05, "soft"],
            [700, 1.05],
            [780, 0.86, "enter"],
            [1240, 1, "settle"],
            [START + 4 * SWEEP + 20, 1],
            [START + 4 * SWEEP + 220, 0.93, "soft"],
            [START + LOOP - 80, 1, "settle"],
            [START + LOOP + 4 * SWEEP + 20, 1],
            [START + LOOP + 4 * SWEEP + 220, 0.93, "soft"],
            [END - 80, 1, "settle"],
            [END + 280, 1],
            [END + 460, 0.88, "soft"],
            [END + 620, 1.07, "enter"],
            [END + 1100, 1, "settle"],
        ],
        rot: [
            [1260, 0],
            [1370, -6, "soft"],
            [1500, 6, "sway"],
            [1630, -4, "sway"],
            [1900, 0, "settle"],
            [START, 0],
            [START + 3 * SWEEP, 3, "sway"],
            [START + LOOP - 120, 0, "soft"],
            [START + LOOP, 0],
            [START + LOOP + 3 * SWEEP, 3, "sway"],
            [END - 120, 0, "soft"],
        ],
    },
    props: [
        {
            id: "glasses",
            kind: "glasses",
            anchor: "face",
            follow: 9,
            move: {
                x: [[60, 0], ...counter],
                y: [
                    [260, -132],
                    [700, 1, "fall"],
                    [840, -11, "rise"],
                    [980, 6, "fall"],
                    [1500, 6],
                    [1640, -2, "soft"],
                    [1860, 0, "settle"],
                    [END + 440, 0],
                    [END + 760, -84, "rise"],
                    [END + 960, -118, "soft"],
                ],
                rot: [
                    [260, -26],
                    [700, 5, "soft"],
                    [980, 11, "soft"],
                    [1360, 11],
                    [1500, -5, "soft"],
                    [1880, 0, "settle"],
                    [END + 440, 0],
                    [END + 960, 34, "soft"],
                ],
                k: [
                    [260, 0],
                    [440, 1, "enter"],
                    [END + 640, 1],
                    [END + 960, 0, "exit"],
                ],
            },
        },
    ],
});

export default [readingGlasses];
