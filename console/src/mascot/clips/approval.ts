import "./props";
import { defineClip, type Key } from "../clip";
import { registerProp } from "../props";
import { hop, step } from "./kit";

export const approvalExpectant = defineClip({
    id: "approval.expectant",
    still: 1400,
    state: "approval",
    weight: "common",
    duration: 8200,
    loop: [1300, 7300],
    faces: [
        [40, "notice", 160],
        [520, "hope", 240],
        [3560, "serious", 200],
        [4560, "hope", 220],
        [5900, "bright", 240],
        [6700, "hope", 280],
        [7500, "hi", 300],
    ],
    gaze: [
        [40, 0, -5, 140],
        [900, 0, 0, 200],
        [2000, 15, 13, 210],
        [2900, 0, -2, 200],
        [3540, -14, 13, 220],
        [4500, 0, -5, 200],
        [6900, 0, 0, 260],
    ],
    blinks: [1960, 2160, 4460, 5880],
    autoBlink: false,
    move: {
        y: [[260, 0], [420, -13, "rise"], [580, 0, "fall"]],
        x: [[1960, 0], [2360, 6, "soft"], [2880, 6], [3500, 0, "settle"], [3560, 0], [3960, -6, "soft"], [4440, -6], [5060, 0, "settle"]],
        sy: [
            [40, 1],
            [230, 0.88, "soft"],
            [420, 1.06, "enter"],
            [560, 1.01, "soft"],
            [640, 0.91, "enter"],
            [1200, 1, "settle"],
            [1960, 1],
            [2360, 0.95, "soft"],
            [2820, 0.95],
            [3180, 1.05, "enter"],
            [3560, 1.03, "sway"],
            [3960, 0.95, "soft"],
            [4420, 0.95],
            [4780, 1.09, "enter"],
            [5840, 1.075, "sway"],
            [6020, 0.94, "soft"],
            [6700, 1, "settle"],
        ],
        rot: [
            [1980, 0],
            [2400, 5, "soft"],
            [2880, 5],
            [3460, -3, "settle"],
            [3580, -3],
            [4000, -7, "soft"],
            [4460, -7],
            [4980, 8, "soft"],
            [5840, 9.5, "sway"],
            [6560, 0, "settle"],
        ],
    },
});

registerProp("sign", {
    layer: "back",
    box: [-46, -170, 46, 0],
    draw: () =>
        `<rect class="mascot-tan" x="-7" y="-92" width="14" height="92" rx="6"/><rect class="mascot-sky" x="-46" y="-170" width="92" height="92" rx="20"/><path class="mascot-line-paper" stroke-width="14" d="M-15 -138A15.5 15.5 0 1 1 5 -125Q0 -122 0 -115"/><circle class="mascot-paper" cy="-95" r="8"/>`,
});

export const approvalSign = defineClip({
    id: "approval.sign",
    still: 1900,
    state: "approval",
    weight: "common",
    duration: 8600,
    loop: [1900, 7300],
    faces: [
        [60, "effort", 160],
        [460, "notice", 140],
        [1100, "show", 220],
        [2300, "bright", 200],
        [3000, "hope", 240],
        [5000, "show", 220],
        [6000, "bright", 240],
        [6850, "show", 240],
        [7900, "hi", 280],
    ],
    gaze: [
        [60, 0, 9, 140],
        [460, 0, -15, 160],
        [1050, 15, -9, 220],
        [2300, 0, 0, 220],
        [4500, 15, -10, 220],
        [5600, 0, -1, 220],
        [6900, 15, -9, 240],
        [7450, 0, 0, 200],
    ],
    blinks: [2180, 4420, 6900],
    autoBlink: false,
    move: {
        k: [[640, 1], [1150, 0.78, "soft"], [7560, 0.78], [8060, 1, "soft"]],
        x: [[640, 0], [1180, -56, "enter"], [7560, -56], [8080, 0, "soft"]],
        rot: [
            [680, 0],
            [860, -7, "soft"],
            [1320, 5, "soft"],
            [1800, 0, "settle"],
            [2350, 0],
            [2800, 8, "soft"],
            [4300, 9, "sway"],
            [4700, -4, "soft"],
            [6600, -5, "sway"],
            [7200, 0, "soft"],
        ],
        y: [...hop(300, 12, 0, 120), ...hop(3260, 17, 0, 140), ...hop(3560, 9, 0, 110)],
        sy: [
            [60, 1],
            [270, 0.84, "soft"],
            [420, 1.08, "enter"],
            [600, 0.95, "soft"],
            [1000, 1, "settle"],
            [3060, 1],
            [3240, 0.88, "soft"],
            [3380, 1.06, "enter"],
            [3560, 0.92, "soft"],
            [3680, 1.04, "enter"],
            [3800, 0.93, "soft"],
            [4300, 1, "settle"],
        ],
    },
    props: [
        {
            id: "sign",
            kind: "sign",
            move: {
                x: [[260, 0], [660, 0], [1140, 88, "enter"]],
                y: [[260, 110], [560, 56, "enter"], [700, 60, "soft"], [1140, 88, "soft"], [7600, 88], [7720, 76, "rise"], [7980, 120, "exit"]],
                rot: [
                    [700, 0],
                    [900, -9, "soft"],
                    [1180, 11, "soft"],
                    [1750, 3, "settle"],
                    [3500, 3],
                    [3620, 8, "enter"],
                    [4200, 3, "settle"],
                    [5000, 3],
                    [5500, 6, "sway"],
                    [6300, 0, "sway"],
                    [7000, 3, "sway"],
                ],
                k: [[260, 0.3], [560, 0.96, "enter"], [7720, 0.96], [7980, 0, "exit"]],
                show: [[259, 0], [260, 1, "hold"]],
            },
        },
    ],
});

const PLATE = { x: 98, y: 22 } as const;
const HEAD_LID = { x: -56, y: -38 } as const;

registerProp("stand", {
    layer: "front",
    box: [-46, -6, 46, 68],
    draw: () =>
        `<rect class="mascot-shade" x="-7" y="4" width="14" height="60" rx="5"/><rect class="mascot-shade" x="-28" y="56" width="56" height="12" rx="6"/><rect class="mascot-main" x="-46" y="-6" width="92" height="14" rx="7"/>`,
});

registerProp("letter", {
    layer: "front",
    box: [-32, -46, 32, 0],
    draw: () =>
        `<rect class="mascot-tan" x="-32" y="-46" width="64" height="46" rx="8"/><path class="mascot-line-ink" stroke-width="5" d="M-24 -38L0 -18L24 -38"/><circle class="mascot-warm" cy="-18" r="10"/>`,
});

registerProp("lid", {
    layer: "front",
    box: [-46, -66, 46, 0],
    draw: () =>
        `<circle class="mascot-shade" cy="-57" r="9"/><path class="mascot-main" d="M-42 0A42 50 0 0 1 42 0Z"/><path class="mascot-line-paper" stroke-width="7" d="M-26 -16Q-21 -31 -9 -37"/><rect class="mascot-shade" x="-46" y="-8" width="92" height="8" rx="4"/>`,
});

const LAUNCH = 2480;
const LANDED = LAUNCH + 620;
const RETURN = 6180;
const HOME = RETURN + 560;

const rattle = (at: number): Key[] => [
    [at, 0],
    [at + 80, -6, "soft"],
    [at + 170, 6, "soft"],
    [at + 260, -4, "soft"],
    [at + 350, 0, "soft"],
];

export const approvalCloche = defineClip({
    id: "approval.cloche",
    still: 5200,
    state: "approval",
    weight: "common",
    duration: 8300,
    loop: [900, 7300],
    faces: [
        [60, "calm", 180],
        [1240, "notice", 140],
        [1900, "effort", 150],
        [LAUNCH + 60, "notice", 120],
        [LANDED - 10, "grimace", 80],
        [3700, "bright", 200],
        [4500, "hope", 220],
        [5900, "effort", 150],
        [RETURN + 250, "bright", 200],
        [7000, "calm", 200],
        [7800, "hi", 280],
    ],
    gaze: [
        [60, 15, 4, 180],
        [1750, 15, 6, 160],
        [LAUNCH + 60, 13, -15, 160],
        [LAUNCH + 330, 0, -16, 200],
        [3700, 15, 5, 220],
        [4500, 0, 0, 220],
        [RETURN + 60, 11, -14, 200],
        [HOME, 15, 4, 180],
        [7450, 0, 0, 220],
    ],
    blinks: [1160, 3640, 5300, 6900],
    autoBlink: false,
    move: {
        k: step(60, 1, 0.78, 7440),
        x: step(60, 0, -58, 7440),
        y: [[LAUNCH - 330, 0], [LAUNCH - 160, -30, "rise"], [LAUNCH, 0, "fall"], [RETURN - 140, 0], [RETURN + 10, -26, "rise"], [RETURN + 160, 0, "fall"]],
        sy: [
            [1240, 1],
            [1400, 1.07, "enter"],
            [1850, 1, "soft"],
            [LAUNCH - 340, 0.8, "soft"],
            [LAUNCH - 200, 1.1, "enter"],
            [LAUNCH - 10, 1.05, "soft"],
            [LAUNCH + 60, 0.78, "enter"],
            [LAUNCH + 400, 1.05, "soft"],
            [LANDED, 1.02],
            [LANDED + 70, 0.76, "enter"],
            [LANDED + 520, 1, "settle"],
            [RETURN - 400, 1],
            [RETURN - 150, 0.8, "soft"],
            [RETURN, 1.12, "enter"],
            [RETURN + 150, 1.03, "soft"],
            [RETURN + 230, 0.86, "enter"],
            [RETURN + 700, 1, "settle"],
        ],
        rot: [[4400, 0], [4850, 7, "soft"], [5600, 8, "sway"], [5950, 0, "soft"]],
    },
    props: [
        {
            id: "letter",
            kind: "letter",
            move: {
                x: [[LANDED, PLATE.x]],
                y: [[3900, PLATE.y - 5], [4060, PLATE.y - 24, "rise"], [4220, PLATE.y - 5, "fall"]],
                rot: [[3900, 0], [4060, -9, "soft"], [4220, 5, "soft"], [4500, 0, "settle"]],
                show: [[LAUNCH - 1, 0], [LAUNCH, 1, "hold"], [HOME - 1, 1], [HOME, 0, "hold"]],
            },
        },
        {
            id: "stand",
            kind: "stand",
            move: {
                x: [[160, PLATE.x]],
                y: [[160, 60], [440, PLATE.y - 4, "enter"], [560, PLATE.y, "soft"], [7560, PLATE.y], [7840, 60, "exit"]],
                k: [[160, 0], [440, 1, "enter"], [7560, 1], [7840, 0, "exit"]],
            },
        },
        {
            id: "lid",
            kind: "lid",
            move: {
                x: [[160, PLATE.x], [LAUNCH, PLATE.x], [LANDED, HEAD_LID.x, "linear"], [RETURN, HEAD_LID.x], [HOME, PLATE.x, "linear"]],
                y: [
                    [160, 56],
                    [440, PLATE.y - 9, "enter"],
                    [560, PLATE.y - 5, "soft"],
                    [LAUNCH, PLATE.y - 5],
                    [LAUNCH + 330, -98, "rise"],
                    [LANDED, HEAD_LID.y, "fall"],
                    [RETURN, HEAD_LID.y - 20],
                    [RETURN + 210, -98, "rise"],
                    [HOME, PLATE.y - 5, "fall"],
                    [HOME + 90, PLATE.y - 15, "rise"],
                    [HOME + 180, PLATE.y - 5, "fall"],
                    [7560, PLATE.y - 5],
                    [7840, 56, "exit"],
                ],
                rot: [...rattle(1240), ...rattle(1720), [LAUNCH, 0], [LANDED, -360, "linear"], [LANDED + 1, 0, "hold"], [RETURN, 0], [HOME, 360, "linear"], [HOME + 1, 0, "hold"]],
                k: [[160, 0], [440, 1, "enter"], [7560, 1], [7840, 0, "exit"]],
                show: [[LANDED - 1, 1], [LANDED, 0, "hold"], [RETURN - 1, 0], [RETURN, 1, "hold"]],
            },
        },
        {
            id: "helmet",
            kind: "lid",
            anchor: "head",
            follow: 0,
            move: {
                y: [[LANDED, 6]],
                rot: [[LANDED, 0], [LANDED + 160, -9, "soft"], [LANDED + 700, -4, "settle"], [RETURN - 200, -4], [RETURN, 0, "soft"]],
                k: [[LANDED, 1.35]],
                show: [[LANDED - 1, 0], [LANDED, 1, "hold"], [RETURN - 1, 1], [RETURN, 0, "hold"]],
            },
        },
    ],
});

export default [approvalExpectant, approvalSign, approvalCloche];
