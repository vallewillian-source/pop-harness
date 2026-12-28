import "./props";
import { defineClip, type Key, type PropUse } from "../clip";
import { registerProp } from "../props";
import { hop, part, spring } from "./kit";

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
        k: [[1150, 1], [1550, 0.86, "soft"], [5750, 0.86], [6200, 1, "soft"]],
        y: [[2400, 0], [2560, 13, "soft"], [2720, 13], [2880, -5, "rise"], [3060, 13, "fall"], [3300, 13], [5700, 13], [6100, 0, "soft"]],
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
                    [2990, -29, "rise"],
                    [3240, -26, "fall"],
                    [3340, -33, "rise"],
                    [3450, -26, "fall"],
                    [5600, -26],
                    [5720, -31, "soft"],
                    [6000, 16, "exit"],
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

registerProp("cheek", {
    layer: "back",
    box: [-36, -36, 36, 36],
    leave: "fade",
    draw: () => `<circle r="36" fill="#f7ad2c"/>`,
});

const CHEWS = [700, 1300, 1900, 2500, 3100];

export const thinkingChew = defineClip({
    id: "thinking.chew",
    state: "thinking",
    weight: "common",
    duration: 5600,
    faces: [
        [60, "munch", 200],
        [3560, "effort", 160],
        [4180, "bright", 220],
        [5150, "hi", 280],
    ],
    gaze: [
        [60, -10, -13, 240],
        [1900, 11, -13, 380],
        [3500, 0, 2, 200],
        [4180, 0, -4, 200],
        [5000, 0, 0, 220],
    ],
    blinks: [1880, 4160],
    autoBlink: false,
    move: {
        mx: [
            [200, 0],
            ...CHEWS.map((at, index): Key => [at, index % 2 === 0 ? -17 : 17, "sway"]),
            [3560, 0, "sway"],
        ],
        my: [
            [400, 0],
            ...CHEWS.flatMap((at): Key[] => [[at, -4, "sway"], [at + 300, 3, "sway"]]),
            [3700, 0, "sway"],
        ],
        rot: [
            [200, 0],
            ...CHEWS.map((at, index): Key => [at, index % 2 === 0 ? -6 : 6, "sway"]),
            [3600, 0, "sway"],
        ],
        sy: [
            [400, 1],
            ...CHEWS.flatMap((at): Key[] => [[at, 0.95, "sway"], [at + 300, 1.03, "sway"]]),
            [3700, 1.1, "soft"],
            [3920, 0.84, "fall"],
            [4120, 1.07, "enter"],
            [4700, 1, "settle"],
        ],
        dy: [[3560, 0], [3720, -6, "soft"], [3920, 9, "fall"], [4300, 0, "settle"]],
    },
    props: [
        {
            id: "cheek",
            kind: "cheek",
            anchor: "head",
            follow: 0,
            move: {
                x: [[300, -50], ...CHEWS.map((at, index): Key => [at, index % 2 === 0 ? -80 : 80, "sway"]), [3560, 0, "sway"]],
                y: [[300, 94], [3560, 100]],
                k: [[300, 0.2], [700, 1, "soft"], [3300, 1], [3560, 0.3, "soft"]],
                show: [[290, 0], [300, 1, "hold"], [3560, 1], [3570, 0, "hold"]],
            },
        },
    ],
});

const CUBE_LOOKS = [
    ["warm", "sky", "good", "paper"],
    ["good", "warm", "sky", "good"],
    ["good", "good", "warm", "good"],
    ["good", "good", "good", "good"],
] as const;

registerProp("cube", {
    layer: "front",
    box: [-32, -32, 32, 32],
    draw: () =>
        `<rect class="mascot-ink" x="-32" y="-32" width="64" height="64" rx="12"/>${[
            [-26, -26],
            [2, -26],
            [2, 2],
            [-26, 2],
        ]
            .map(([x, y], index) => `<rect data-part="cell-${index}" x="${x}" y="${y}" width="24" height="24" rx="6"/>`)
            .join("")}`,
    level: (node, value) => {
        const look = CUBE_LOOKS[Math.min(3, Math.max(0, Math.round(value)))] as readonly string[];
        look.forEach((name, index) => part(node, `cell-${index}`)?.setAttribute("class", `mascot-${name}`));
    },
});

const TOSSES = [1500, 2700, 3900];
const CUBE_REST = -30;

export const thinkingCube = defineClip({
    id: "thinking.cube",
    still: 2500,
    state: "thinking",
    weight: "common",
    duration: 6700,
    faces: [
        [60, "think", 240],
        ...TOSSES.flatMap((at, index): [number, "effort" | "think" | "cheer", number][] => [
            [at - 160, "effort", 110],
            [at + 330, index === 2 ? "cheer" : "think", 180],
        ]),
        [5400, "bright", 240],
        [6250, "hi", 280],
    ],
    gaze: [
        [60, 0, -17, 220],
        ...TOSSES.flatMap((at): [number, number, number, number][] => [
            [at - 170, 0, -4, 110],
            [at + 20, 0, -18, 110],
            [at + 460, -6, -16, 180],
            [at + 760, 6, -16, 240],
        ]),
        [5300, 0, -12, 200],
        [6100, 0, 0, 220],
    ],
    blinks: [1000, 5380],
    autoBlink: false,
    move: {
        k: [[80, 1], [520, 0.82, "soft"], [5700, 0.82], [6200, 1, "soft"]],
        y: TOSSES.flatMap((at) => hop(at, 13, 0, 110)),
        sy: TOSSES.flatMap((at) => spring(at, 0.84, 1.1, 110)),
        rot: [
            [800, 0],
            [1200, 5, "soft"],
            [1400, 0, "soft"],
            [2100, 0],
            [2400, -5, "soft"],
            [2600, 0, "soft"],
            [4600, 0],
            [4800, -6, "soft"],
            [5080, 6, "sway"],
            [5360, 0, "sway"],
        ],
    },
    props: [
        {
            id: "cube",
            kind: "cube",
            anchor: "head",
            follow: 0,
            move: {
                y: [
                    [380, -100],
                    [760, CUBE_REST, "fall"],
                    [880, CUBE_REST - 14, "rise"],
                    [1000, CUBE_REST, "fall"],
                    ...TOSSES.flatMap((at): Key[] => [
                        [at + 60, CUBE_REST],
                        [at + 270, CUBE_REST - 54, "rise"],
                        [at + 480, CUBE_REST, "fall"],
                        [at + 570, CUBE_REST - 9, "rise"],
                        [at + 660, CUBE_REST, "fall"],
                    ]),
                    [5560, CUBE_REST],
                    [5760, CUBE_REST - 22, "rise"],
                    [6020, 40, "fall"],
                ],
                rot: [
                    [380, -40],
                    [760, 0, "soft"],
                    ...TOSSES.flatMap((at, index): Key[] => [
                        [at + 60, index * 90],
                        [at + 480, (index + 1) * 90, "soft"],
                    ]),
                ],
                k: [[380, 0], [560, 1.15, "enter"], [5800, 1.15], [6020, 0, "fall"]],
                stretch: TOSSES.flatMap((at): Key[] => [
                    [at + 60, 1],
                    [at + 440, 1, "soft"],
                    [at + 510, 0.86, "enter"],
                    [at + 800, 1, "settle"],
                ]),
                level: [
                    [380, 0],
                    ...TOSSES.map((at, index): Key => [at + 200, index + 1, "hold"]),
                ],
            },
        },
    ],
});

const cog = (radius: number, teeth: number): string => {
    let path = "";
    for (let index = 0; index < teeth; index += 1) {
        const at = (shift: number, reach: number) => {
            const angle = ((index + shift) / teeth) * 2 * Math.PI;
            return `${(Math.cos(angle) * reach).toFixed(1)} ${(Math.sin(angle) * reach).toFixed(1)}`;
        };
        path += `${index === 0 ? "M" : "L"}${at(-0.27, radius)}L${at(-0.17, radius + 12)}L${at(0.17, radius + 12)}L${at(0.27, radius)}`;
    }
    return `${path}Z`;
};

registerProp("cog-big", {
    layer: "back",
    box: [-52, -52, 52, 52],
    draw: () =>
        `<path class="mascot-main" stroke="var(--mascot-main)" stroke-width="5" stroke-linejoin="round" d="${cog(35, 8)}"/><circle class="mascot-ink" r="13"/>`,
});

registerProp("cog-small", {
    layer: "back",
    box: [-41, -41, 41, 41],
    draw: () =>
        `<path class="mascot-shade" stroke="var(--mascot-shade)" stroke-width="5" stroke-linejoin="round" d="${cog(24, 6)}"/><circle class="mascot-ink" r="9"/>`,
});

const JAM = 2900;
const FREE = 4300;

const jamKeys = (stuck: number, swing: number): Key[] =>
    Array.from({ length: 8 }, (_, index): Key => [JAM + 90 + index * 80, stuck + (index % 2 ? -swing : swing), "sway"]);

export const thinkingGears = defineClip({
    id: "thinking.gears",
    still: 1800,
    state: "thinking",
    weight: "common",
    duration: 7600,
    faces: [
        [60, "think", 240],
        [JAM + 60, "doubt", 160],
        [FREE - 200, "effort", 130],
        [FREE + 260, "bright", 200],
        [7050, "hi", 280],
    ],
    gaze: [
        [60, 9, -16, 220],
        [1500, -10, -16, 320],
        [JAM + 40, 3, -18, 150],
        [FREE - 220, 0, 3, 140],
        [FREE + 200, 3, -17, 180],
        [5600, -8, -15, 300],
        [6900, 0, 0, 220],
    ],
    blinks: [1480, 3700, 5580],
    autoBlink: false,
    move: {
        k: [[80, 1], [560, 0.84, "soft"], [6500, 0.84], [7000, 1, "soft"]],
        y: hop(FREE, 24, 0, 140),
        x: [[JAM - 120, 0], ...jamKeys(0, 1.6), [JAM + 760, 0, "soft"]],
        sy: [
            [JAM, 1],
            [JAM + 260, 0.95, "soft"],
            [JAM + 800, 0.95],
            ...spring(FREE, 0.78, 1.12, 140).slice(1),
        ],
        rot: [[1200, 0], [1700, -4, "soft"], [2700, 4, "sway"], [JAM + 60, 0, "soft"], [5200, 0], [5700, -4, "soft"], [6400, 0, "sway"]],
    },
    props: [
        {
            id: "big",
            kind: "cog-big",
            anchor: "head",
            follow: 6,
            move: {
                x: [[380, -22], [6600, -22]],
                y: [[380, 60], [820, -20, "spring"], [6500, -20], [6900, 62, "exit"]],
                k: [[380, 0.9], [760, 1.05, "soft"]],
                show: [[370, 0], [380, 1, "hold"], [6900, 1], [6910, 0, "hold"]],
                rot: [
                    [380, 0],
                    [1000, 40, "exit"],
                    [2700, 270, "linear"],
                    [JAM, 285, "rise"],
                    ...jamKeys(285, 4),
                    [FREE + 60, 285, "soft"],
                    [FREE + 700, 390, "move"],
                    [6500, 660, "linear"],
                    [6900, 690, "rise"],
                ],
            },
        },
        {
            id: "small",
            kind: "cog-small",
            anchor: "head",
            follow: 6,
            move: {
                x: [[440, 48], [6600, 48]],
                y: [[440, 70], [900, 2, "spring"], [6460, 2], [6840, 70, "exit"]],
                k: [[440, 0.9], [800, 1.05, "soft"]],
                show: [[430, 0], [440, 1, "hold"], [6840, 1], [6850, 0, "hold"]],
                rot: [
                    [380, 15],
                    [1000, -38, "exit"],
                    [2700, -345, "linear"],
                    [JAM, -365, "rise"],
                    ...jamKeys(-365, 6),
                    [FREE + 60, -365, "soft"],
                    [FREE + 700, -505, "move"],
                    [6500, -865, "linear"],
                    [6900, -905, "rise"],
                ],
            },
        },
    ],
});

export default [thinkingBalance, thinkingChew, thinkingCube, thinkingGears, thinkingIdea];
