import "./props";
import { defineClip } from "../clip";
import { clamp } from "../ease";
import { registerProp } from "../props";
import { DUO, fall, part, step, thud } from "./kit";

registerProp("hourglass", {
    layer: "back",
    box: [-37, -53, 37, 53],
    draw: () =>
        `<path class="mascot-glass" d="M-26 -42H26C26 -18 9 -10 9 0C9 10 26 18 26 42H-26C-26 18 -9 10 -9 0C-9 -10 -26 -18 -26 -42Z"/><path data-part="up" class="mascot-warm"/><path data-part="down" class="mascot-warm"/><rect class="mascot-shade" x="-37" y="-53" width="74" height="13" rx="6"/><rect class="mascot-shade" x="-37" y="40" width="74" height="13" rx="6"/>`,
    level: (node, value) => {
        const fallen = clamp(value);
        const top = -34 + 30 * fallen;
        const half = 3 + 19 * (1 - fallen);
        part(node, "up")?.setAttribute("d", fallen > 0.97 ? "" : `M${-half} ${top}H${half}Q${half * 0.6} -10 4 -2H-4Q${-half * 0.6} -10 ${-half} ${top}Z`);
        const high = 40 - 30 * Math.sqrt(fallen);
        part(node, "down")?.setAttribute("d", fallen < 0.03 ? "" : `M-21 40Q-17 ${high + 8} 0 ${high}Q17 ${high + 8} 21 40Z`);
    },
});

const PUSH = 4700;

export const patienceHourglass = defineClip({
    id: "patience.hourglass",
    still: 2600,
    state: "patience",
    weight: "common",
    duration: 8800,
    faces: [
        [60, "calm", 220],
        [1500, "think", 260],
        [3300, "serious", 260],
        [4300, "notice", 180],
        [4520, "effort", 130],
        [5150, "show", 220],
        [8200, "hi", 280],
    ],
    gaze: [
        [120, 16, 4, 200],
        [1500, 17, 12, 260],
        [3000, 3, -14, 260],
        [3900, 17, 12, 220],
        [4980, 17, -8, 160],
        [5700, 17, 10, 260],
        [7000, 0, 0, 240],
    ],
    blinks: [1480, 2980, 3920, 6980],
    autoBlink: false,
    move: {
        k: step(100, 1, DUO.k, 7500),
        x: [
            [100, 0],
            [560, DUO.x, "soft"],
            [PUSH - 380, DUO.x],
            [PUSH - 90, DUO.x - 12, "soft"],
            [PUSH + 90, DUO.x + 19, "exit"],
            [PUSH + 700, DUO.x, "settle"],
            [7500, DUO.x],
            [7980, 0, "soft"],
        ],
        rot: [
            [2900, 0],
            [3300, -6, "soft"],
            [3860, -6],
            [4200, 5, "soft"],
            [PUSH - 90, -8, "soft"],
            [PUSH + 90, 13, "exit"],
            [PUSH + 760, 0, "settle"],
        ],
        sy: [
            [3000, 1],
            [3400, 0.93, "soft"],
            [3900, 1, "soft"],
            [PUSH - 380, 1],
            [PUSH - 90, 0.9, "soft"],
            [PUSH + 90, 1.05, "enter"],
            [PUSH + 700, 1, "settle"],
            [6200, 1],
            [6500, 0.95, "soft"],
            [6950, 1, "settle"],
        ],
    },
    props: [
        {
            id: "glass",
            kind: "hourglass",
            move: {
                x: [
                    [360, -20],
                    [860, 104, "enter"],
                    [PUSH + 70, 104],
                    [PUSH + 330, 108, "enter"],
                    [PUSH + 640, 104, "soft"],
                    [7300, 104],
                    [7800, -10, "exit"],
                ],
                y: [
                    [360, 34],
                    [560, 6, "rise"],
                    [800, 36, "fall"],
                    [900, 28, "rise"],
                    [1000, 36, "fall"],
                    [PUSH + 70, 36],
                    ...fall(PUSH + 330, -18, 36, 12, 260),
                    [7300, 36],
                    [7500, 16, "rise"],
                    [7800, 36, "fall"],
                ],
                rot: [
                    [360, -30],
                    [860, 0, "soft"],
                    [PUSH + 70, 0],
                    [PUSH + 590, 180, "sway"],
                    [7300, 180],
                    [7800, 160, "soft"],
                ],
                stretch: [...thud(810), ...thud(PUSH + 590)],
                k: [[360, 0.6], [700, 0.96, "enter"], [PUSH + 80, 0.96], [PUSH + 330, 0.8, "soft"], [PUSH + 560, 0.96, "soft"], [7600, 0.96], [7800, 0.5, "soft"]],
                show: [[340, 0], [350, 1, "hold"], [7800, 1], [7810, 0, "hold"]],
                level: [[900, 0.06], [4100, 1, "linear"], [PUSH + 590, 1], [7300, 0.35, "linear"]],
            },
        },
    ],
});

export default [patienceHourglass];
