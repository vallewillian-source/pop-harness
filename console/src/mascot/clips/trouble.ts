import "./props";
import { defineClip, type Key } from "../clip";
import { clamp, mix } from "../ease";
import { registerProp } from "../props";
import { hop, part, step } from "./kit";

export const errorStumble = defineClip({
    id: "error.stumble",
    still: 2300,
    state: "error",
    weight: "common",
    duration: 5200,
    faces: [
        [120, "notice", 110],
        [980, "effort", 110],
        [1420, "sheepish", 240],
        [3400, "effort", 160],
        [3820, "calm", 220],
        [4700, "hi", 300],
    ],
    gaze: [
        [40, 14, 3, 150],
        [240, 18, 12, 120],
        [960, 6, 6, 120],
        [1500, -18, 5, 260],
        [2350, 0, -2, 170],
        [2760, -16, 8, 200],
        [3780, 0, -3, 200],
        [4600, 0, 0, 200],
    ],
    blinks: [1480, 2330, 2740],
    autoBlink: false,
    move: {
        x: [
            [60, 0],
            [250, 9, "exit"],
            [560, 21, "rise"],
            [800, 23, "soft"],
            [1200, 15, "soft"],
            [2900, 13, "soft"],
            [3400, 13],
            [3900, 0, "move"],
        ],
        y: [[230, 0], [430, -15, "rise"], [640, 0, "fall"]],
        rot: [
            [60, 0],
            [220, -5, "soft"],
            [520, 23, "enter"],
            [690, 25, "soft"],
            [1000, -11, "sway"],
            [1290, 7, "sway"],
            [1560, -3, "sway"],
            [1820, 0, "sway"],
            [2760, -3, "soft"],
            [3380, -3],
            [3500, 7, "soft"],
            [3620, -7, "sway"],
            [3740, 5, "sway"],
            [4200, 0, "settle"],
        ],
        sy: [
            [100, 1],
            [230, 0.95, "soft"],
            [430, 1.06, "enter"],
            [620, 1.02, "soft"],
            [700, 0.84, "enter"],
            [1240, 1, "settle"],
            [1440, 1],
            [1900, 0.94, "soft"],
            [3300, 0.94],
            [3480, 0.89, "soft"],
            [3860, 1.04, "enter"],
            [4500, 1, "settle"],
        ],
        ground: [[200, 0], [340, 0.8, "soft"], [700, 0.8], [1100, 0, "soft"]],
    },
    props: [
        {
            id: "drop",
            kind: "drop",
            anchor: "head",
            follow: 6,
            move: {
                x: [[1820, 62], [2300, 70, "soft"], [3300, 80, "soft"], [3420, 82], [3720, 128, "rise"]],
                y: [[1820, 26], [2300, 31, "soft"], [3300, 64, "fall"], [3420, 66], [3560, 48, "rise"], [3760, 86, "fall"]],
                rot: [[1820, 0], [3420, 0], [3720, -60, "soft"]],
                k: [[1820, 0], [2160, 1, "spring"], [3500, 1], [3760, 0, "fall"]],
                stretch: [[2400, 1], [3200, 1.14, "soft"], [3420, 0.92, "enter"], [3600, 1.1, "soft"]],
            },
        },
    ],
});

registerProp("cord", {
    layer: "back",
    box: [-190, -26, 62, 26],
    draw: () =>
        `<g data-part="male"><path fill="none" stroke="#59656f" stroke-width="12" stroke-linecap="round" d="M-46 0C-80 0 -84 20 -148 20"/><path fill="none" stroke="#a9b5be" stroke-width="9" stroke-linecap="round" d="M-8 -9H14M-8 9H14"/><rect class="mascot-warm" x="-48" y="-23" width="42" height="46" rx="12"/></g><g><path fill="none" stroke="#59656f" stroke-width="12" stroke-linecap="round" d="M38 0H56"/><rect class="mascot-warm" x="4" y="-24" width="40" height="48" rx="12"/></g>`,
    level: (node, value) => part(node, "male")?.setAttribute("transform", `translate(${(-34 * (1 - clamp(value))).toFixed(1)} 0)`),
});

registerProp("spark", {
    layer: "front",
    leave: "fade",
    box: [-18, -26, 18, 26],
    draw: () => `<path class="mascot-lit" stroke="#c98508" stroke-width="4" stroke-linejoin="round" d="M4 -24L-15 4H-2L-5 24L15 -5H2Z"/>`,
});

const JOIN = 3060;

export const errorCord = defineClip({
    id: "error.cord",
    still: 1800,
    state: "error",
    weight: "common",
    duration: 5400,
    faces: [
        [60, "notice", 130],
        [900, "grimace", 160],
        [2000, "sheepish", 200],
        [2660, "effort", 150],
        [JOIN + 160, "bright", 200],
        [4900, "hi", 260],
    ],
    gaze: [
        [60, 15, 13, 160],
        [1300, 0, 0, 200],
        [2000, 15, 14, 200],
        [JOIN + 160, 13, 10, 160],
        [3800, 0, 0, 200],
    ],
    blinks: [1960, 3780],
    autoBlink: false,
    move: {
        k: step(60, 1, 0.76, 4150),
        x: [
            [60, 0],
            [500, -66, "soft"],
            [820, -66],
            ...Array.from({ length: 6 }, (_, index): Key => [880 + index * 60, index % 2 ? -63 : -70, "soft"]),
            [1300, -66, "soft"],
            [2560, -66],
            [2860, -84, "soft"],
            [JOIN, -36, "exit"],
            [JOIN + 420, -62, "soft"],
            [4150, -62],
            [4640, 0, "soft"],
        ],
        rot: [[1200, 0], [1500, -4, "soft"], [2000, -4], [2560, 0, "soft"], [2860, -9, "soft"], [JOIN, 12, "exit"], [JOIN + 560, 0, "settle"]],
        sy: [[780, 1], [880, 1.08, "enter"], [1300, 0.92, "soft"], [2500, 0.92], [2860, 0.88, "soft"], [JOIN, 1.05, "exit"], [JOIN + 90, 0.92, "enter"], [JOIN + 560, 1, "settle"], [3820, 1], [3960, 0.92, "soft"], [4400, 1, "settle"]],
        dy: [[3800, 0], [3950, 8, "soft"], [4200, 0, "soft"]],
    },
    props: [
        {
            id: "cord",
            kind: "cord",
            move: {
                x: [[180, 96], [JOIN, 96], [JOIN + 80, 99, "enter"], [JOIN + 420, 96, "settle"]],
                y: [[180, 100], [420, 58, "enter"], [560, 62, "soft"], [4150, 62], [4420, 104, "exit"]],
                k: [[180, 0], [460, 1, "enter"], [4180, 1], [4420, 0, "exit"]],
                level: [[2880, 0], [JOIN, 1, "exit"]],
                rot: [[JOIN, 0], [JOIN + 80, 3, "enter"], [JOIN + 420, 0, "settle"]],
            },
        },
        {
            id: "spark",
            kind: "spark",
            move: {
                x: [[700, 82], [2100, 82]],
                y: [[700, 16]],
                rot: [[700, 0], [860, 8, "hold"], [1960, -12, "hold"]],
                k: [[700, 0], [780, 1.15, "enter"], [960, 1], [1040, 0, "exit"], [1760, 0], [1840, 1, "enter"], [1980, 1], [2060, 0, "exit"]],
            },
        },
    ],
});

export const errorShrink = defineClip({
    id: "error.shrink",
    still: 1500,
    state: "error",
    weight: "common",
    duration: 5000,
    faces: [
        [40, "notice", 110],
        [420, "grimace", 130],
        [1050, "sheepish", 220],
        [2950, "serious", 180],
        [3950, "bright", 220],
        [4500, "hi", 280],
    ],
    gaze: [
        [40, 0, 3, 120],
        [420, 0, 7, 120],
        [1200, -17, 3, 220],
        [1900, 17, 3, 260],
        [2550, 0, -3, 200],
        [3950, 0, 0, 200],
    ],
    blinks: [1820, 2500],
    autoBlink: false,
    move: {
        k: [[380, 1], [620, 0.46, "exit"], [760, 0.52, "soft"], [2700, 0.52], [2950, 0.46, "soft"], [3130, 1.1, "enter"], [3500, 1, "soft"]],
        y: [...hop(80, 20, 0, 130), ...hop(3560, 13, 0, 120)],
        x: [
            [760, 0],
            ...Array.from({ length: 10 }, (_, index): Key => [820 + index * 55, index % 2 ? -2.5 : 2.5, "soft"]),
            [1420, 0, "soft"],
        ],
        sy: [
            [40, 1],
            [80, 0.94, "soft"],
            [200, 1.12, "enter"],
            [360, 1.02, "soft"],
            [600, 0.82, "exit"],
            [1000, 1, "settle"],
            [2700, 1],
            [2950, 0.7, "soft"],
            [3110, 1.16, "enter"],
            [3560, 0.94, "settle"],
            [3680, 1.06, "enter"],
            [3800, 0.92, "soft"],
            [4300, 1, "settle"],
        ],
        rot: [[1150, 0], [1500, -7, "soft"], [1900, -7], [2250, 7, "soft"], [2600, 0, "soft"]],
    },
});

const SHEET = [[-34, -44], [0, -44], [34, -44], [34, 0], [34, 44], [0, 44], [-34, 44], [-34, 0]] as const;
const WAD = [[-17, -17], [3, -25], [20, -14], [25, 5], [14, 20], [-3, 24], [-20, 16], [-25, -2]] as const;

registerProp("plan", {
    layer: "front",
    box: (level) => [-36 + 9 * clamp(level), -46 + 19 * clamp(level), 36 - 9 * clamp(level), 46 - 19 * clamp(level)],
    draw: () =>
        `<path data-part="sheet" class="mascot-paper" stroke="var(--mascot-paper)" stroke-width="4" stroke-linejoin="round"/><path data-part="lines" class="mascot-line-sky" stroke-width="9" d="M-18 -24H18M-18 -3H18M-18 18H2"/><path data-part="folds" class="mascot-line-main" stroke-width="6" d="M-12 -7L1 1L12 -9M1 1L-4 14"/>`,
    level: (node, value) => {
        const crush = clamp(value);
        const points = SHEET.map(([x, y], index) => {
            const [wx, wy] = WAD[index] as readonly [number, number];
            return `${mix(x, wx, crush).toFixed(1)} ${mix(y, wy, crush).toFixed(1)}`;
        });
        part(node, "sheet")?.setAttribute("d", `M${points.join("L")}Z`);
        part(node, "lines")?.setAttribute("visibility", crush < 0.35 ? "visible" : "hidden");
        part(node, "folds")?.setAttribute("visibility", crush > 0.35 ? "visible" : "hidden");
    },
});

const CRUSH = 2200;

export const declinedPlan = defineClip({
    id: "declined.plan",
    still: 1050,
    state: "declined",
    weight: "common",
    duration: 5900,
    faces: [
        [60, "calm", 180],
        [620, "sheepish", 200],
        [1780, "effort", 150],
        [CRUSH + 330, "calm", 200],
        [3500, "notice", 140],
        [3950, "bright", 220],
        [5400, "hi", 260],
    ],
    gaze: [
        [60, 15, 6, 180],
        [650, 0, -9, 220],
        [1600, 15, 6, 180],
        [CRUSH + 200, 15, 14, 200],
        [3450, 15, 5, 180],
        [4300, 0, 0, 220],
    ],
    blinks: [1560, 3000],
    autoBlink: false,
    move: {
        k: step(60, 1, 0.76, 4700),
        x: [
            [60, 0],
            [500, -60, "soft"],
            [1700, -60],
            [1980, -80, "soft"],
            [CRUSH, -14, "exit"],
            [CRUSH + 420, -62, "soft"],
            [4700, -62],
            [5180, 0, "soft"],
        ],
        y: [[640, 0], [860, -16, "soft"], [1240, -16], [1420, 0, "fall"], ...hop(2760, 26, 0, 150), ...hop(4100, 14, 0, 125)],
        rot: [[640, 0], [900, 10, "enter"], [1240, 10], [1460, 0, "soft"], [1700, 0], [1980, -10, "soft"], [CRUSH, 15, "exit"], [CRUSH + 520, 0, "settle"]],
        sy: [
            [540, 1],
            [660, 0.93, "soft"],
            [880, 1.14, "enter"],
            [1240, 1.12],
            [1470, 0.88, "exit"],
            [1800, 1, "settle"],
            [CRUSH - 30, 1.05, "soft"],
            [CRUSH + 80, 0.9, "enter"],
            [CRUSH + 420, 1, "settle"],
            [2700, 0.86, "soft"],
            [2840, 1.08, "enter"],
            [3060, 0.8, "soft"],
            [3480, 1, "settle"],
            [3960, 1],
            [4090, 0.9, "soft"],
            [4200, 1.06, "enter"],
            [4380, 0.93, "soft"],
            [4700, 1, "settle"],
        ],
    },
    props: [
        {
            id: "plan",
            kind: "plan",
            move: {
                x: [[160, 98], [CRUSH - 20, 98], [CRUSH + 90, 108, "enter"], [CRUSH + 360, 100, "soft"], [3060, 100], [3420, 128, "rise"]],
                y: [[160, 90], [440, 32, "enter"], [560, 38, "soft"], [CRUSH + 90, 26, "enter"], [CRUSH + 330, 62, "fall"], [CRUSH + 430, 48, "rise"], [CRUSH + 530, 62, "fall"], [3060, 62], [3200, 4, "rise"], [3420, 70, "fall"]],
                rot: [[660, 0], [900, -7, "enter"], [1400, 0, "soft"], [CRUSH - 20, 0], [CRUSH + 330, 80, "soft"], [CRUSH + 530, 110, "soft"], [3060, 110], [3420, 320, "soft"]],
                k: [[160, 0], [440, 1, "enter"], [3200, 1], [3420, 0, "exit"]],
                level: [[CRUSH - 20, 0], [CRUSH + 80, 0.8, "enter"], [CRUSH + 200, 1, "soft"]],
            },
        },
        {
            id: "fresh",
            kind: "plan",
            move: {
                x: [[3380, 98]],
                y: [[3380, 90], [3680, 30, "enter"], [3820, 38, "soft"], [4720, 38], [4960, 92, "exit"]],
                rot: [[3380, -16], [3900, 0, "settle"]],
                k: [[3380, 0], [3660, 1, "enter"], [4720, 1], [4960, 0, "exit"]],
                stretch: [[3560, 1.12], [3700, 0.94, "soft"], [4000, 1, "settle"]],
            },
        },
    ],
});

registerProp("antenna", {
    layer: "back",
    box: [-14, -66, 14, 8],
    draw: () => `<path fill="none" stroke="#84909a" stroke-width="9" stroke-linecap="round" d="M0 4V-50"/><circle class="mascot-warm" cy="-53" r="13"/>`,
});

const BARS = [22, 40, 58, 76] as const;

registerProp("signal", {
    layer: "front",
    box: [-46, -78, 46, 0],
    draw: () =>
        BARS.map(
            (height, index) => `<rect data-part="bar-${index}" class="mascot-shade" x="${-46 + index * 24.5}" y="${-height}" width="18.5" height="${height}" rx="6"/>`,
        ).join(""),
    level: (node, value) =>
        BARS.forEach((_, index) => {
            const bar = part(node, `bar-${index}`);
            const lit = value > index + 0.5;
            bar?.setAttribute("class", lit ? "mascot-good" : "mascot-shade");
            bar?.setAttribute("opacity", lit ? "1" : "0.55");
        }),
});

const LEAN: readonly Key[] = [
    [1300, 0],
    [1900, -13, "sway"],
    [2600, -13],
    [3400, 14, "sway"],
    [4200, 14],
    [4700, 0, "sway"],
    [6400, 0],
    [6900, -5, "sway"],
    [7500, 0, "sway"],
];

export const offlineAntenna = defineClip({
    id: "offline.antenna",
    still: 2400,
    state: "offline",
    weight: "common",
    duration: 8900,
    loop: [1300, 7700],
    faces: [
        [60, "notice", 160],
        [900, "think", 220],
        [2350, "hope", 180],
        [2900, "doubt", 200],
        [4850, "effort", 160],
        [5350, "hope", 160],
        [6150, "sheepish", 220],
        [7300, "think", 240],
        [8300, "hi", 280],
    ],
    gaze: [
        [60, 0, -16, 170],
        [900, 15, 8, 200],
        [1500, -10, -15, 240],
        [2350, 15, 8, 180],
        [3000, 12, -15, 240],
        [4300, 15, 8, 200],
        [5300, 14, 6, 160],
        [6300, 0, 0, 240],
        [7200, 15, 8, 240],
        [8100, 0, 0, 200],
    ],
    blinks: [2920, 4320, 6280],
    autoBlink: false,
    move: {
        k: step(100, 1, 0.76, 7950),
        x: [[100, 0], [560, -56, "soft"], [1300, -56], [1900, -66, "sway"], [2600, -66], [3400, -48, "sway"], [4200, -48], [4700, -56, "sway"], [7950, -56], [8430, 0, "soft"]],
        y: [[100, 0], [560, 8, "soft"], ...hop(5000, 24, 8, 150), ...hop(5350, 24, 8, 150), [7950, 8], [8430, 0, "soft"]],
        rot: LEAN.map((key) => key),
        sy: [
            [300, 1],
            [560, 0.9, "soft"],
            [860, 1, "settle"],
            [1300, 1],
            [1900, 1.06, "sway"],
            [2700, 1.06],
            [3000, 0.98, "soft"],
            [3400, 1.06, "sway"],
            [4300, 1.02, "soft"],
            [4980, 0.84, "soft"],
            [5120, 1.08, "enter"],
            [5340, 0.86, "soft"],
            [5470, 1.08, "enter"],
            [5700, 0.88, "soft"],
            [6150, 0.93, "settle"],
            [7000, 0.93],
            [7600, 1, "soft"],
        ],
    },
    props: [
        {
            id: "antenna",
            kind: "antenna",
            anchor: "head",
            follow: 7,
            move: {
                y: [[260, 46], [560, 0, "spring"], [7900, 0], [8180, 46, "exit"]],
                k: [[260, 0.4], [480, 1, "enter"], [7950, 1], [8180, 0.4, "exit"]],
                rot: [[600, 0], [780, 12, "soft"], [1200, 0, "settle"], ...LEAN.map(([at, value, ease]): Key => [at + 60, value * 0.7, ease])],
                show: [[259, 0], [260, 1, "hold"], [8179, 1], [8180, 0, "hold"]],
            },
        },
        {
            id: "signal",
            kind: "signal",
            move: {
                x: [[420, 100]],
                y: [[420, 88]],
                k: [[420, 0], [720, 1, "enter"], [7950, 1], [8200, 0, "exit"]],
                stretch: [[600, 1.12], [740, 0.92, "soft"], [1060, 1, "settle"]],
                level: [[2329, 0], [2330, 1, "hold"], [2800, 0, "hold"], [5330, 1, "hold"], [5520, 2, "hold"], [6060, 0, "hold"]],
            },
        },
    ],
});

export default [errorStumble, errorCord, errorShrink, declinedPlan, offlineAntenna];
