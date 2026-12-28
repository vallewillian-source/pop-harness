import "./props";
import { defineClip } from "../clip";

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

export default [doneJump];
