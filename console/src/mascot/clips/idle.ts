import "./props";
import { defineClip } from "../clip";

export const idleAlive = defineClip({
    id: "idle.alive",
    still: 0,
    state: "idle",
    weight: "common",
    role: "base",
    duration: 12000,
    loop: [0, 12000],
    gaze: [[0, 0, 0, 1]],
    glances: true,
});

export const idleLookAround = defineClip({
    id: "idle.look-around",
    state: "idle",
    weight: "common",
    duration: 5600,
    faces: [
        [120, "calm", 260],
        [1720, "notice", 200],
        [2500, "calm", 260],
        [4300, "bright", 260],
        [5050, "hi", 300],
    ],
    gaze: [
        [120, -21, -3, 190],
        [1500, 19, -5, 260],
        [2300, 21, -12, 160],
        [3300, 8, 10, 200],
        [4200, 0, 0, 220],
    ],
    blinks: [1530, 3310, 4900],
    autoBlink: false,
    move: {
        x: [[180, 0], [560, -9, "soft"], [1430, -9], [2050, 10, "move"], [3300, 10], [3800, 0, "soft"]],
        rot: [[230, 0], [640, -7, "soft"], [1420, -7], [1540, -9.5, "sway"], [2130, 7, "move"], [3300, 7], [3950, 0, "settle"]],
        skew: [[200, 0], [620, -3, "soft"], [1440, -3], [2080, 4, "move"], [3280, 4], [3900, 0, "settle"]],
        sy: [
            [1360, 1],
            [1530, 0.94, "soft"],
            [1960, 1.07, "enter"],
            [2320, 1.05, "soft"],
            [2560, 1.09, "soft"],
            [3260, 1.09],
            [3420, 0.93, "fall"],
            [4060, 1, "settle"],
        ],
    },
});

export const idleWhistle = defineClip({
    id: "idle.whistle",
    state: "idle",
    weight: "uncommon",
    duration: 6700,
    faces: [
        [150, "whistle", 260],
        [5500, "bright", 300],
        [6250, "hi", 300],
    ],
    gaze: [
        [80, 9, -11, 220],
        [2350, -3, -12, 420],
        [3900, 9, -11, 420],
        [5500, 0, 0, 220],
    ],
    blinks: [640, 2400, 3950, 5520],
    autoBlink: false,
    move: {
        rot: [
            [200, 0],
            [620, 5, "soft"],
            [1330, -5, "sway"],
            [2040, 5, "sway"],
            [2750, -5, "sway"],
            [3460, 5, "sway"],
            [4170, -5, "sway"],
            [4880, 4, "sway"],
            [5600, 0, "settle"],
        ],
        k: [[200, 1], [640, 0.93, "soft"], [5500, 0.93], [6000, 1, "soft"]],
        x: [
            [200, 0],
            [660, -10, "soft"],
            [1370, -18, "sway"],
            [2080, -10, "sway"],
            [2790, -18, "sway"],
            [3500, -10, "sway"],
            [4210, -18, "sway"],
            [4920, -11, "sway"],
            [5500, -11],
            [6050, 0, "soft"],
        ],
        sy: [
            [420, 1],
            [560, 0.94, "soft"],
            [760, 1.04, "enter"],
            [1240, 0.965, "sway"],
            [1480, 1.03, "enter"],
            [1950, 0.965, "sway"],
            [2190, 1.04, "enter"],
            [2660, 0.965, "sway"],
            [2900, 1.03, "enter"],
            [3370, 0.965, "sway"],
            [3610, 1.04, "enter"],
            [4080, 0.965, "sway"],
            [4320, 1.03, "enter"],
            [4900, 1, "sway"],
        ],
        m2: [
            [700, 0],
            [800, 4, "enter"],
            [1200, 0, "soft"],
            [2120, 0],
            [2220, 4, "enter"],
            [2620, 0, "soft"],
            [3560, 0],
            [3660, 4, "enter"],
            [4060, 0, "soft"],
        ],
    },
    props: [
        {
            id: "one",
            kind: "note",
            move: {
                x: [[720, 40], [1280, 112, "enter"], [1870, 103, "sway"], [2500, 104, "sway"]],
                y: [[720, 14], [1280, -18, "enter"], [2500, -116, "sway"]],
                rot: [[720, -34], [1340, 12, "soft"], [1920, -9, "sway"], [2500, 10, "sway"]],
                k: [[720, 0], [1060, 1, "spring"], [2220, 1], [2500, 0, "exit"]],
            },
        },
        {
            id: "two",
            kind: "notes",
            move: {
                x: [[2140, 40], [2700, 116, "enter"], [3290, 107, "sway"], [3920, 120, "sway"]],
                y: [[2140, 14], [2700, -18, "enter"], [3920, -116, "sway"]],
                rot: [[2140, 34], [2760, -12, "soft"], [3340, 9, "sway"], [3920, -10, "sway"]],
                k: [[2140, 0], [2480, 1, "spring"], [3640, 1], [3920, 0, "exit"]],
            },
        },
        {
            id: "three",
            kind: "note",
            move: {
                x: [[3580, 40], [4140, 108, "enter"], [4730, 99, "sway"], [5360, 116, "sway"]],
                y: [[3580, 14], [4140, -18, "enter"], [5360, -116, "sway"]],
                rot: [[3580, -34], [4200, 12, "soft"], [4780, -9, "sway"], [5360, 10, "sway"]],
                k: [[3580, 0], [3920, 1, "spring"], [5080, 1], [5360, 0, "exit"]],
            },
        },
    ],
});

export default [idleAlive, idleLookAround, idleWhistle];
