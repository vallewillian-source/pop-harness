import { defineClip, type Key } from "../clip";
import { hop } from "./kit";

export const noticedPerk = defineClip({
    id: "noticed.perk",
    still: 500,
    state: "noticed",
    weight: "common",
    duration: 2800,
    faces: [
        [10, "hope", 140],
        [620, "bright", 200],
        [2350, "hi", 260],
    ],
    move: {
        sy: [[10, 1], [150, 0.93, "soft"], [330, 1.12, "enter"], [700, 1.05, "soft"], [1900, 1.05], [2400, 1, "soft"]],
        rot: [[620, 0], [900, 6, "soft"], [1250, -5, "sway"], [1600, 4, "sway"], [2000, 0, "sway"]],
        k: [[60, 1], [330, 1.04, "enter"], [1900, 1.04], [2400, 1, "soft"]],
    },
});

const GIGGLES = Array.from({ length: 7 }, (_, index) => 330 + index * 125);

export const nudgeGiggle = defineClip({
    id: "nudge.giggle",
    still: 600,
    state: "nudge",
    weight: "common",
    duration: 2700,
    faces: [
        [0, "grimace", 80],
        [230, "cheer", 110],
        [1500, "bright", 220],
        [2250, "hi", 260],
    ],
    gaze: [[0, 0, 4, 90], [1500, 0, 0, 180]],
    blinks: [1900],
    autoBlink: false,
    move: {
        sy: [
            [0, 1],
            [140, 0.82, "soft"],
            [290, 1.08, "soft"],
            ...GIGGLES.map((at, index): Key => [at + 70, index % 2 ? 1.045 : 0.93, "sway"]),
            [1700, 1, "settle"],
        ],
        rot: [[230, 0], ...GIGGLES.map((at, index): Key => [at + 70, (index % 2 ? -1 : 1) * (6 - index * 0.7), "sway"]), [1500, 0, "soft"]],
        y: [[250, 0], ...hop(300, 10, 0, 90), ...hop(550, 8, 0, 90), ...hop(800, 6, 0, 90)],
    },
});

export const helloSlide = defineClip({
    id: "hello.slide",
    still: 1900,
    state: "hello",
    weight: "common",
    opens: "hidden",
    duration: 3700,
    faces: [
        [-10, "notice", 1],
        [560, "effort", 100],
        [980, "bright", 180],
        [1750, "wink", 180],
        [2450, "bright", 200],
        [3250, "hi", 260],
    ],
    gaze: [[-10, 16, 0, 1], [700, 0, 0, 200]],
    blinks: [2420],
    autoBlink: false,
    move: {
        k: [[0, 0.02], [60, 0.02], [460, 0.98, "enter"], [700, 1, "soft"]],
        x: [[60, -96], [600, 16, "enter"], [1050, 0, "settle"]],
        skew: [[60, -13], [420, -10], [640, 12, "enter"], [1150, 0, "settle"]],
        sy: [
            [60, 0.88],
            [480, 0.92, "soft"],
            [680, 1.1, "enter"],
            [1200, 1, "settle"],
            [1280, 1],
            [1440, 0.86, "soft"],
            [1570, 1.09, "enter"],
            [1760, 0.92, "soft"],
            [2200, 1, "settle"],
        ],
        y: [[1430, 0], [1590, -22, "rise"], [1750, 0, "fall"]],
        rot: [[1500, 0], [1740, 10, "soft"], [2000, 9], [2250, -8, "sway"], [2500, 7, "sway"], [2900, 0, "sway"]],
    },
});

export default [noticedPerk, nudgeGiggle, helloSlide];
