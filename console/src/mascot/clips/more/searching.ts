import "../props";
import { defineClip, type Key } from "../../clip";
import { registerProp } from "../../props";
import { bake } from "../shapes";
import { part, shown, step, swell, wave } from "../kit";

registerProp("binoculars", {
    layer: "front",
    box: [-70, -34, 70, 34],
    draw: () =>
        `<rect class="mascot-shade" x="-14" y="-15" width="28" height="20" rx="6"/><circle class="mascot-ink" cx="-34" r="33"/><circle class="mascot-ink" cx="34" r="33"/><circle class="mascot-sky" cx="-34" r="22"/><circle class="mascot-sky" cx="34" r="22"/><path fill="none" stroke="#fff" stroke-width="7" stroke-linecap="round" d="M-46 -4Q-44 -13 -36 -14M22 -4Q24 -13 32 -14"/>`,
});

const FOUND = 4300;

export const searchingBinoculars = defineClip({
    id: "searching.binoculars",
    still: 1400,
    state: "searching",
    weight: "uncommon",
    duration: 7000,
    faces: [
        [80, "calm", 200],
        [900, "serious", 160],
        [FOUND, "notice", 90],
        [5250, "bright", 200],
        [6500, "hi", 260],
    ],
    gaze: [[80, 0, 10, 180], [900, -12, 0, 260], [1700, -14, -2, 400], [2500, 13, -2, 900], [3700, 9, -4, 200], [5150, 17, -5, 200], [6100, 0, 0, 220]],
    blinks: [5230, 6080],
    autoBlink: false,
    move: {
        rot: [[900, 0], [1300, -7, "soft"], [2300, -7], [3400, 7, "sway"], [FOUND - 100, 7], [FOUND + 200, 4, "enter"], [5600, 0, "settle"]],
        x: [[900, 0], [1300, -16, "soft"], [2300, -16], [3400, 16, "sway"], [FOUND, 16], [FOUND + 220, 26, "enter"], [5100, 26], [5600, 0, "soft"]],
        sy: [[2280, 1], [2500, 0.95, "soft"], [3300, 1.03, "soft"], [FOUND, 1], [FOUND + 170, 1.12, "enter"], [FOUND + 700, 1.05, "soft"], [5400, 1, "settle"]],
        k: [[80, 1], [FOUND, 1], [FOUND + 220, 1.05, "enter"], [5200, 1.05], [5700, 1, "soft"]],
    },
    props: [
        {
            id: "binoculars",
            kind: "binoculars",
            anchor: "face",
            follow: 0,
            move: {
                x: [[300, 0]],
                y: [[300, 90], [900, 0, "enter"], [2500, 0], [2620, -3, "soft"], [2760, 0, "soft"], [5000, 0], [5350, 60, "soft"], [6000, 60], [6350, 100, "exit"]],
                k: [[300, 0.3], [620, 1, "enter"], [6000, 0.95], [6350, 0.1, "exit"]],
                rot: [[300, -16], [900, 0, "spring"], [5000, 0], [5350, -6, "soft"]],
                show: shown(300, 6350),
            },
        },
    ],
});

registerProp("dish", {
    layer: "front",
    box: [-46, -66, 46, 4],
    draw: () =>
        `<path class="mascot-line-shade" stroke-width="9" d="M0 2V-26"/><g data-part="dish"><path class="mascot-main" d="M-40 -58Q-34 -22 0 -22Q34 -22 40 -58Q0 -44 -40 -58Z"/><path class="mascot-line-shade" stroke-width="6" d="M0 -36V-56"/><circle class="mascot-warm" cy="-60" r="7"/></g>`,
    level: (node, value) => {
        const turn = Math.cos(value * 2 * Math.PI);
        part(node, "dish")?.setAttribute("transform", `scale(${(Math.sign(turn || 1) * Math.max(0.2, Math.abs(turn))).toFixed(3)} 1)`);
    },
});
registerProp("beep", {
    layer: "front",
    leave: "fade",
    box: [-34, -34, 34, 4],
    draw: () => `<path class="mascot-line-good" stroke-width="9" d="M-30 -14A34 34 0 0 1 30 -14M-16 0A18 18 0 0 1 16 0"/>`,
});

const BEEPS = [4300, 4700] as const;

export const searchingRadar = defineClip({
    id: "searching.radar",
    still: 4500,
    state: "searching",
    weight: "uncommon",
    duration: 6800,
    faces: [
        [80, "calm", 200],
        [900, "serious", 200],
        [BEEPS[0], "notice", 80],
        [5250, "bright", 200],
        [6300, "hi", 260],
    ],
    gaze: [[80, 0, -17, 200], [1000, -17, -8, 400], [1700, 17, -8, 700], [2500, -17, -8, 700], [3300, 17, -8, 700], [BEEPS[0], 0, -18, 90], [5900, 0, 0, 220]],
    blinks: [900, 2450, 5230],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.84, 5700),
        y: step(80, 0, 10, 5700),
        sy: [[300, 1], [480, 0.9, "soft"], [660, 1.06, "enter"], [1000, 1, "settle"], ...BEEPS.flatMap((at): Key[] => [[at - 40, 1], [at + 60, 1.1, "enter"], [at + 340, 1, "soft"]]), [5600, 0.95, "soft"], [6100, 1, "soft"]],
        rot: [[1000, 0], [1400, -4, "sway"], [2100, 4, "sway"], [2900, -4, "sway"], [3700, 4, "sway"], [BEEPS[0], 0, "soft"]],
    },
    props: [
        {
            id: "dish",
            kind: "dish",
            anchor: "head",
            follow: 0,
            move: {
                x: [[0, 0]],
                y: [[380, 20], [760, 6, "spring"], [5600, 6], [5900, 34, "exit"]],
                k: [[380, 0], [700, 1, "enter"], [5600, 1], [5900, 0.2, "exit"]],
                level: [[760, 0], [1000, 0.05, "soft"], [BEEPS[0] - 300, 3.9, "linear"], [BEEPS[0], 4, "enter"]],
                show: shown(380, 5900),
            },
        },
        ...BEEPS.map((at, index) => ({
            id: `beep-${index}`,
            kind: "beep",
            anchor: "head" as const,
            follow: 0,
            move: {
                y: [[at, -58], [at + 420, -76, "rise"]] as Key[],
                k: [[at, 0.5], [at + 300, 1.15, "enter"]] as Key[],
                show: [[at - 1, 0], [at, 1, "hold"], [at + 260, 1], [at + 460, 0]] as Key[],
            },
        })),
    ],
});

registerProp("sleuth-hat", {
    layer: "front",
    box: [-88, -62, 88, 16],
    draw: () =>
        `<path class="mascot-tan" d="M-52 0Q-52 -58 -20 -56Q0 -48 20 -56Q52 -58 52 0Z"/><path class="mascot-dark" d="M-53 -16Q0 -4 53 -16V2H-53Z"/><path class="mascot-tan" d="M-84 2Q-84 -9 -62 -7Q0 6 62 -7Q84 -9 84 2Q84 14 0 14Q-84 14 -84 2Z"/>`,
});
registerProp("mouse", {
    layer: "back",
    box: [-34, -44, 34, 16],
    draw: () =>
        `<circle class="mascot-glass" cx="-22" cy="-28" r="15"/><circle class="mascot-glass" cx="22" cy="-28" r="15"/><circle class="mascot-warm" cx="-22" cy="-28" r="7"/><circle class="mascot-warm" cx="22" cy="-28" r="7"/><ellipse class="mascot-glass" cy="-5" rx="28" ry="21"/><circle fill="#16120a" cx="-10" cy="-9" r="4.5"/><circle fill="#16120a" cx="10" cy="-9" r="4.5"/><circle class="mascot-warm" cy="0" r="5"/>`,
});
registerProp("paw", {
    layer: "front",
    leave: "fade",
    box: [-12, -12, 12, 10],
    draw: () => `<ellipse class="mascot-main" cy="4" rx="9" ry="6"/><path class="mascot-line-main" stroke-width="7" d="M-8 -6h.01M0 -9h.01M8 -6h.01"/>`,
});

const PAWS = Array.from({ length: 6 }, (_, index) => ({ at: 1500 + index * 330, x: -124 + index * 48, y: index % 2 ? 94 : 82 }));
const LIFT = 5000;

export const searchingDetective = defineClip({
    id: "searching.detective",
    still: 2900,
    state: "searching",
    weight: "rare",
    duration: 8600,
    faces: [
        [80, "calm", 200],
        [900, { open: 0.5, arcL: 0, arcR: 0, size: 1.05, sizeL: 1, sizeR: 1, mw: 13, m1: 0, m2: 0, mx: 4, my: 20 }, 200],
        [3900, "doubt", 200],
        [LIFT + 60, "notice", 100],
        [LIFT + 1000, "cheer", 200],
        [8100, "hi", 260],
    ],
    gaze: [[80, 0, -15, 180], [1350, -18, 13, 200], [1900, -10, 14, 400], [2700, 8, 14, 700], [3500, 20, 11, 300], [3950, 18, -8, 260], [4500, 0, -10, 240], [LIFT + 60, 0, -18, 90], [7000, 0, 0, 220]],
    blinks: [1330, 3930, 5900],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.84, 7400),
        y: [[80, 0], [540, 10, "soft"], [820, 10], [900, 16, "enter"], [1300, 10, "settle"], [7400, 10], [7880, 0, "soft"]],
        x: [[1350, 0], [1700, -34, "soft"], [1950, -34], [3400, 26, "linear"], [4000, 26], [4600, 0, "soft"]],
        rot: [[1350, 0], [1700, -6, "soft"], ...bake(1950, 3400, 80, (time) => -4 + 10 * ((time - 1950) / 1450) + 2.5 * Math.sin((time - 1950) / 75)), [4000, 6], [4600, 0, "soft"]],
        sy: [[800, 1], [900, 0.86, "enter"], [1300, 1, "settle"], [1700, 0.93, "soft"], [3400, 0.93], [4200, 1, "soft"], [LIFT, 1], [LIFT + 120, 1.08, "enter"], [LIFT + 700, 1, "settle"]],
    },
    props: [
        ...PAWS.map(({ at, x, y }, index) => ({
            id: `paw-${index}`,
            kind: "paw",
            move: {
                x: [[0, x]] as Key[],
                y: [[0, y]] as Key[],
                rot: [[0, 80]] as Key[],
                k: [[at, 0], [at + 200, 1.05, "spring"]] as Key[],
                show: [[at, 1], [4200 + index * 60, 1], [4500 + index * 60, 0]] as Key[],
            },
        })),
        {
            id: "mouse",
            kind: "mouse",
            anchor: "head",
            follow: 0,
            move: {
                y: [[LIFT - 200, 10], [LIFT + 250, -13, "enter"], [6900, -13], [7150, 12, "exit"]],
                rot: [[LIFT + 700, 0], ...wave(LIFT + 710, 4, 170, 7).slice(1)],
                k: [[LIFT - 200, 0.9]],
                show: shown(LIFT - 200, 7150),
            },
        },
        {
            id: "hat",
            kind: "sleuth-hat",
            anchor: "head",
            follow: 0,
            move: {
                x: [[480, 0]],
                y: [[480, -70], [820, 6, "fall"], [900, 14, "enter"], [1200, 8, "settle"], [LIFT - 200, 8], [LIFT + 220, -46, "enter"], [6900, -46], [7180, 8, "fall"], [7500, 8], [7800, -40, "soft"]],
                rot: [[480, -14], [900, 0, "settle"], [3950, 0], [4500, 0], [LIFT - 450, 0], ...wave(LIFT - 440, 3, 80, 4).slice(1), [LIFT + 220, -9, "enter"], [6900, -9], [7180, 0, "fall"]],
                k: [[480, 0.3], [640, 1, "enter"], [7500, 1], [7800, 0, "exit"]],
                show: shown(480, 7800),
            },
        },
    ],
});

registerProp("article", {
    layer: "front",
    box: [-88, 0, 88, 78],
    draw: () =>
        `<rect class="mascot-paper" x="-88" y="0" width="176" height="78" rx="10"/><path data-part="glow" stroke="#7fd8ae" stroke-width="22" fill="none" d="M-66 40h.1" visibility="hidden"/><path class="mascot-line-main" stroke-width="9" d="M-68 18H56M-68 40H66M-68 61H20"/>`,
    level: (node, value) => {
        const glow = part(node, "glow");
        glow?.setAttribute("visibility", value > 0.01 ? "visible" : "hidden");
        glow?.setAttribute("d", `M-74 40h${(148 * value).toFixed(1)}`);
    },
});
registerProp("marker", {
    layer: "front",
    box: [-12, -80, 12, 2],
    draw: () => `<path class="mascot-good" d="M-6 0H6L8 -12H-8Z"/><path class="mascot-shade" d="M-9 -12H9L11 -24H-11Z"/><rect class="mascot-good" x="-11" y="-78" width="22" height="55" rx="7"/>`,
});

const STROKE = 2300;

export const readingMarker = defineClip({
    id: "reading.marker",
    still: 3300,
    state: "reading",
    weight: "uncommon",
    duration: 6600,
    faces: [
        [80, "read", 220],
        [1750, "notice", 110],
        [STROKE, "effort", 160],
        [STROKE + 950, "proud", 200],
        [6100, "hi", 260],
    ],
    gaze: [[80, -14, 11, 200], [700, 12, 11, 600], [1200, -10, 13, 160], [1750, 8, 14, 120], [STROKE, -14, 13, 120], [STROKE + 100, 15, 13, 750], [STROKE + 1000, 0, 13, 200], [5400, 0, 0, 220]],
    blinks: [1180, 4700],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.86, 5300),
        y: step(80, 0, -52, 5300),
        sy: [[1740, 1], [1860, 1.07, "enter"], [2200, 1, "soft"], ...[3700, 4150].flatMap((at): Key[] => [[at, 1], [at + 130, 0.92, "soft"], [at + 380, 1, "soft"]])],
        dy: [3700, 4150].flatMap((at): Key[] => [[at, 0], [at + 130, 6, "soft"], [at + 380, 0, "soft"]]),
        rot: [[STROKE - 100, 0], [STROKE, -5, "soft"], [STROKE + 800, 5, "sway"], [STROKE + 1200, 0, "settle"]],
        x: [[STROKE - 100, 0], [STROKE, -8, "soft"], [STROKE + 800, 9, "sway"], [STROKE + 1200, 0, "settle"]],
    },
    props: [
        { id: "article", kind: "article", move: { ...swell(240, 5350), x: [[240, 0]], y: [[240, 36]], level: [[STROKE, 0], [STROKE + 800, 1, "sway"]] } },
        {
            id: "marker",
            kind: "marker",
            move: {
                x: [[STROKE - 480, 40], [STROKE - 40, -74, "soft"], [STROKE, -74], [STROKE + 800, 74, "sway"], [STROKE + 1150, 96, "soft"]],
                y: [[STROKE - 480, 40], [STROKE - 40, 76, "soft"], [STROKE + 800, 76], [STROKE + 1150, 46, "rise"]],
                rot: [[STROKE - 480, 30], [STROKE, 20, "soft"], [STROKE + 800, 28, "sway"], [STROKE + 1150, 50, "soft"]],
                k: [[STROKE - 480, 0], [STROKE - 240, 1, "enter"], [STROKE + 950, 1], [STROKE + 1150, 0, "exit"]],
            },
        },
    ],
});

export default [searchingBinoculars, searchingRadar, searchingDetective, readingMarker];
