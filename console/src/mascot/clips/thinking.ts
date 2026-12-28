import "./props";
import { defineClip, type Key, type PropUse } from "../clip";

const LOOP: readonly [number, number] = [1900, 7100];

const crown = (x: number) => 80 * (1 - Math.sqrt(Math.max(0, 1 - (x / 104) ** 2))) - 12;

const slide = (seat: number): [number, number][] => {
    const right = seat > 0 ? 34 : seat === 0 ? 25 : 18;
    const left = seat < 0 ? 34 : seat === 0 ? 25 : 18;
    return [
        [2050, seat],
        [2850, seat + right],
        [3150, seat + right + (seat > 0 ? 5 : 2)],
        [3900, seat],
        [4650, seat - left],
        [4950, seat - left - (seat < 0 ? 5 : 2)],
        [5700, seat],
    ];
};

const juggled = (id: string, seat: number, delay: number): PropUse => {
    const at = 380 + delay;
    const home = crown(seat);
    const x: Key[] = [[at, seat * 0.2], [at + 420, seat, "enter"]];
    const y: Key[] = [
        [at, 26],
        [at + 230, -46, "rise"],
        [at + 440, home, "fall"],
        [at + 540, home - 9, "rise"],
        [at + 640, home, "fall"],
    ];
    const turns = slide(seat).map(([time, spot]): [number, number] => [time + delay * 0.3, spot]);
    turns.forEach(([time, spot], index) => {
        const previous = turns[index - 1];
        x.push([time, spot, "sway"]);
        if (previous === undefined) {
            y.push([time, home]);
            return;
        }
        for (const part of [0.25, 0.5, 0.75, 1]) {
            const eased = 0.5 - 0.5 * Math.cos(Math.PI * part);
            y.push([
                previous[0] + (time - previous[0]) * part,
                crown(previous[1] + (spot - previous[1]) * eased),
                "linear",
            ]);
        }
    });
    const hop = 6000 + delay * 0.9;
    y.push([hop, home], [hop + 170, home - 25, "rise"], [hop + 340, home, "fall"], [hop + 420, home - 5, "rise"], [hop + 500, home, "fall"]);
    const leave = LOOP[1] + 380 + delay * 0.6;
    x.push([LOOP[1] + 100, seat], [leave + 220, seat * 0.3, "exit"]);
    y.push([LOOP[1] + 100, home], [leave, home - 28, "rise"], [leave + 200, 24, "fall"]);
    return {
        id,
        kind: "dot",
        anchor: "head",
        follow: 5,
        move: {
            x,
            y,
            k: [[at, 0], [at + 200, 1, "enter"], [leave + 60, 1], [leave + 200, 0, "fall"]],
            stretch: [
                [at + 20, 1.25],
                [at + 230, 1, "soft"],
                [at + 420, 1.14, "fall"],
                [at + 470, 0.8, "enter"],
                [at + 760, 1, "settle"],
                [hop, 1],
                [hop + 60, 1.16, "soft"],
                [hop + 170, 1, "soft"],
                [hop + 330, 1.12, "fall"],
                [hop + 375, 0.82, "enter"],
                [hop + 620, 1, "settle"],
            ],
        },
    };
};

export const thinkingBalance = defineClip({
    id: "thinking.balance",
    still: 1700,
    state: "thinking",
    weight: "common",
    duration: LOOP[1] + 1200,
    loop: LOOP,
    faces: [
        [60, "think", 240],
        [2560, "effort", 130],
        [2900, "notice", 150],
        [3700, "think", 260],
        [4400, "effort", 130],
        [4740, "notice", 150],
        [5500, "think", 260],
        [LOOP[1] + 340, "hi", 300],
    ],
    gaze: [
        [60, 13, -15, 210],
        [1100, 0, -17, 240],
        [2200, 17, -13, 280],
        [3600, 0, -17, 360],
        [4100, -17, -13, 300],
        [5400, 0, -17, 360],
        [LOOP[1] + 560, 0, 0, 220],
    ],
    blinks: [1500, 3640, 5440],
    autoBlink: false,
    move: {
        y: [[60, 0], [420, 12, "soft"], [LOOP[1] + 800, 12], [LOOP[1] + 1150, 0, "soft"]],
        sy: [
            [120, 1],
            [330, 0.92, "soft"],
            [620, 1.03, "enter"],
            [800, 0.97, "soft"],
            [960, 1.01, "soft"],
            [1300, 1, "soft"],
            [2500, 1],
            [2760, 0.92, "soft"],
            [2960, 1.03, "enter"],
            [3500, 1, "soft"],
            [4340, 1],
            [4600, 0.92, "soft"],
            [4800, 1.03, "enter"],
            [5400, 1, "soft"],
            [5900, 1],
            [6030, 0.955, "soft"],
            [6240, 1.02, "enter"],
            [6700, 1, "soft"],
            [LOOP[1] + 80, 1],
            [LOOP[1] + 260, 0.93, "soft"],
            [LOOP[1] + 800, 1, "settle"],
        ],
        rot: [
            [2000, 0],
            [2700, 8, "sway"],
            [2820, 9, "soft"],
            [3150, -5, "move"],
            [3850, 0, "sway"],
            [4540, -8, "sway"],
            [4660, -9, "soft"],
            [4990, 5, "move"],
            [5700, 0, "sway"],
        ],
        x: [
            [2500, 0],
            [2820, 5, "soft"],
            [3180, 18, "move"],
            [3900, 0, "sway"],
            [4340, 0],
            [4660, -5, "soft"],
            [5020, -18, "move"],
            [5750, 0, "sway"],
        ],
    },
    props: [juggled("left", -36, 0), juggled("middle", 0, 130), juggled("right", 36, 260)],
});

export const thinkingIdea = defineClip({
    id: "thinking.idea",
    still: 4000,
    state: "thinking",
    weight: "uncommon",
    duration: 6400,
    faces: [
        [60, "think", 240],
        [1650, "doubt", 200],
        [2620, "effort", 130],
        [2920, "notice", 110],
        [3560, "cheer", 200],
        [4700, "bright", 260],
        [5900, "hi", 260],
    ],
    gaze: [
        [60, -13, -12, 230],
        [950, 14, -14, 260],
        [1640, 2, -18, 190],
        [2600, 0, -5, 130],
        [2920, 0, -14, 130],
        [3560, 0, -5, 200],
        [4700, 0, -13, 220],
        [5600, 0, 0, 220],
    ],
    blinks: [960, 2280],
    autoBlink: false,
    move: {
        rot: [
            [120, 0],
            [560, -6, "soft"],
            [950, -6],
            [1400, 6, "move"],
            [1650, 6],
            [2050, 0, "settle"],
            [3560, 0],
            [3800, -7, "soft"],
            [4180, 6, "sway"],
            [4640, 0, "sway"],
        ],
        y: [[2400, 0], [2560, 13, "soft"], [2720, 13], [2880, -17, "rise"], [3060, 13, "fall"], [3300, 13], [5700, 13], [6100, 0, "soft"]],
        sy: [
            [2360, 1],
            [2560, 0.8, "soft"],
            [2720, 0.78, "soft"],
            [2880, 1.12, "enter"],
            [3050, 1.04, "soft"],
            [3120, 0.86, "enter"],
            [3560, 1, "settle"],
        ],
        ground: [[2500, 0], [2700, 1, "soft"], [3060, 1], [3400, 0, "soft"]],
    },
    props: [
        {
            id: "bulb",
            kind: "bulb",
            anchor: "head",
            follow: 0,
            move: {
                x: [[1450, 0], [6100, 0]],
                y: [
                    [1450, -16],
                    [1900, -30, "spring"],
                    [2600, -30],
                    [2720, -34, "soft"],
                    [2880, -20, "soft"],
                    [2990, -58, "rise"],
                    [3240, -26, "fall"],
                    [3340, -33, "rise"],
                    [3450, -26, "fall"],
                    [5600, -26],
                    [5720, -20, "soft"],
                    [6000, -62, "exit"],
                ],
                rot: [
                    [1450, -24],
                    [2050, 0, "spring"],
                    [2880, 0],
                    [2990, 16, "enter"],
                    [3240, -7, "soft"],
                    [3760, 0, "settle"],
                ],
                k: [[1450, 0], [1820, 1, "spring"], [2880, 1], [2990, 1.08, "enter"], [3460, 1, "settle"], [5700, 1], [6000, 0, "exit"]],
                level: [
                    [2120, 0],
                    [2150, 0.85, "linear"],
                    [2220, 0, "linear"],
                    [2300, 0],
                    [2330, 0.6, "linear"],
                    [2410, 0, "linear"],
                    [2890, 0],
                    [2930, 1, "linear"],
                    [3200, 2, "enter"],
                    [4300, 2],
                    [4560, 1, "soft"],
                    [5650, 1],
                    [5900, 0, "soft"],
                ],
            },
        },
    ],
});

export default [thinkingBalance, thinkingIdea];
