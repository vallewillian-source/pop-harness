import "./props";
import { defineClip, type Key } from "../clip";
import { clamp } from "../ease";
import { registerProp } from "../props";
import { part, step } from "./kit";
import { bake } from "./shapes";

export const doneJump = defineClip({
    id: "done.jump",
    still: 2200,
    state: "done",
    weight: "common",
    duration: 3500,
    faces: [
        [20, "effort", 120],
        [290, "cheer", 90],
        [1720, "wink", 220],
        [2500, "bright", 220],
        [3080, "hi", 280],
    ],
    gaze: [
        [20, 0, 9, 130],
        [280, 0, -8, 110],
        [1000, 0, 0, 200],
        [1700, 4, 0, 200],
        [2500, 0, 0, 220],
    ],
    autoBlink: false,
    blinks: [2520],
    move: {
        y: [
            [40, 0],
            [280, 5, "soft"],
            [520, -46, "rise"],
            [600, -46],
            [830, 0, "fall"],
            [930, 0],
            [1080, -13, "rise"],
            [1230, 0, "fall"],
        ],
        rot: [
            [120, 0],
            [280, 4, "soft"],
            [540, -12, "enter"],
            [820, 5, "soft"],
            [1100, -3, "soft"],
            [1700, 0, "settle"],
            [1720, 0],
            [2020, 6, "soft"],
            [2480, 6],
            [3000, 0, "settle"],
        ],
        sy: [
            [30, 1],
            [270, 0.74, "soft"],
            [380, 1.13, "enter"],
            [560, 1.02, "soft"],
            [800, 1.08, "soft"],
            [880, 0.76, "enter"],
            [1080, 1.07, "enter"],
            [1210, 1.02, "soft"],
            [1290, 0.9, "enter"],
            [1900, 1, "settle"],
        ],
        ground: [[60, 0], [260, 1, "soft"], [1260, 1], [1700, 0, "soft"]],
    },
});

registerProp("receipt", {
    layer: "front",
    box: [-42, -112, 46, 8],
    draw: () =>
        `<rect class="mascot-paper" x="-42" y="-112" width="84" height="112" rx="12"/><path class="mascot-line-main" stroke-width="9" d="M-24 -90H24M-24 -70H6"/><g data-part="stamp" visibility="hidden"><circle class="mascot-good" r="27"/><path class="mascot-line-paper" stroke-width="10" d="M-12 1L-4 10L13 -9"/></g>`,
    level: (node, value) => {
        const stamp = part(node, "stamp");
        stamp?.setAttribute("visibility", value > 0.02 ? "visible" : "hidden");
        stamp?.setAttribute("transform", `translate(4 -34) rotate(-10) scale(${clamp(value, 0, 1.3).toFixed(3)})`);
    },
});

const STAMP = 1130;

export const doneStamp = defineClip({
    id: "done.stamp",
    still: 1900,
    state: "done",
    weight: "common",
    duration: 3700,
    faces: [
        [40, "calm", 180],
        [820, "effort", 130],
        [STAMP + 260, "proud", 180],
        [3250, "hi", 260],
    ],
    gaze: [
        [40, 15, 6, 160],
        [STAMP + 200, 15, 9, 160],
        [1900, 0, 0, 200],
    ],
    blinks: [3080],
    autoBlink: false,
    move: {
        k: step(40, 1, 0.76, 2650),
        x: [[40, 0], [480, -62, "soft"], [720, -62], [960, -78, "soft"], [STAMP, -20, "exit"], [STAMP + 420, -62, "soft"], [2650, -62], [3120, 0, "soft"]],
        rot: [[700, 0], [960, -13, "soft"], [STAMP, 15, "exit"], [STAMP + 160, 11, "soft"], [STAMP + 520, 0, "settle"]],
        sy: [[700, 1], [950, 0.92, "soft"], [STAMP, 1.05, "exit"], [STAMP + 80, 0.9, "enter"], [STAMP + 500, 1, "settle"], [1900, 1], [2060, 0.91, "soft"], [2440, 1, "settle"]],
        dy: [[1900, 0], [2050, 9, "soft"], [2300, 0, "soft"]],
    },
    props: [
        {
            id: "receipt",
            kind: "receipt",
            move: {
                x: [[120, 98], [STAMP - 10, 98], [STAMP + 70, 102, "enter"], [STAMP + 500, 98, "settle"]],
                y: [[120, 88]],
                rot: [[STAMP - 10, 0], [STAMP + 70, 5, "enter"], [STAMP + 500, 0, "settle"]],
                k: [[120, 0], [440, 1, "enter"], [2700, 1], [2960, 0, "exit"]],
                stretch: [[300, 1.14], [440, 0.92, "soft"], [760, 1, "settle"]],
                level: [[STAMP - 1, 0], [STAMP, 1.3, "hold"], [STAMP + 260, 1, "spring"]],
            },
        },
    ],
});

const WHIRL = 420;
const WHIRL_END = 1620;
const turned = (time: number): number => {
    const u = (time - WHIRL) / (WHIRL_END - WHIRL);
    return (1 - (1 - u) ** 2.1) * 4 * Math.PI;
};
const unveil = (): Key[] => {
    const keys: Key[] = [[WHIRL, 1]];
    let front = true;
    for (let time = WHIRL; time <= WHIRL_END; time += 2) {
        const facing = Math.cos(turned(time)) >= 0;
        if (facing === front) continue;
        front = facing;
        keys.push([time, front ? 1 : 0, "hold"]);
    }
    return keys;
};

export const doneSpin = defineClip({
    id: "done.spin",
    still: 2300,
    state: "done",
    weight: "common",
    duration: 3500,
    faces: [
        [20, "effort", 140],
        [WHIRL + 60, "cheer", 100],
        [1900, "proud", 220],
        [3050, "hi", 260],
    ],
    gaze: [[20, -10, 5, 160], [WHIRL + 60, 0, 0, 90]],
    blinks: [2900],
    autoBlink: false,
    move: {
        wide: [[60, 1], [WHIRL, 1.06, "soft"], ...bake(WHIRL + 16, WHIRL_END, 16, (time) => Math.max(0.07, Math.abs(Math.cos(turned(time)))))],
        veil: unveil(),
        y: [[WHIRL - 20, 0], [WHIRL + 320, -34, "rise"], [WHIRL + 700, -28, "sway"], [WHIRL + 960, 0, "fall"]],
        rot: [[60, 0], [WHIRL - 40, -9, "soft"], [WHIRL + 200, 0, "enter"], [WHIRL_END, 0], [WHIRL_END + 170, 11, "soft"], [WHIRL_END + 900, 0, "settle"]],
        sy: [
            [60, 1],
            [WHIRL - 40, 0.84, "soft"],
            [WHIRL + 160, 1.08, "enter"],
            [WHIRL + 920, 1.03, "soft"],
            [WHIRL + 1010, 0.86, "enter"],
            [WHIRL + 1600, 1, "settle"],
        ],
        ground: [[WHIRL - 60, 0], [WHIRL + 60, 1, "soft"], [WHIRL + 1000, 1], [WHIRL + 1400, 0, "soft"]],
    },
});

export default [doneJump, doneStamp, doneSpin];
