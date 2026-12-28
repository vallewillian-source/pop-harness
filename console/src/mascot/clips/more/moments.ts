import "../props";
import "../trouble";
import { defineClip, type Key, type PropUse } from "../../clip";
import { registerProp } from "../../props";
import { bake } from "../shapes";
import { hop, part, shown, step, swell, wave } from "../kit";

const PAUSES = [1300, 2500, 3700] as const;

export const listeningLong = defineClip({
    id: "listening.long",
    still: 3900,
    state: "listening",
    cue: "long",
    weight: "uncommon",
    duration: 7600,
    faces: [
        [60, "calm", 220],
        [PAUSES[0], { open: 1, arcL: 0, arcR: 0, size: 1.12, sizeL: 1, sizeR: 1, mw: 20, m1: 12, m2: 12, mx: 0, my: 19 }, 180],
        [PAUSES[1], { open: 1, arcL: 0, arcR: 0, size: 1.24, sizeL: 1, sizeR: 1, mw: 13, m1: 1, m2: 1, mx: 0, my: 21 }, 180],
        [PAUSES[2], { open: 1, arcL: 0, arcR: 0, size: 1.38, sizeL: 1, sizeR: 1, mw: 8, m1: -10, m2: 13, mx: 0, my: 26 }, 180],
        [5100, "whistle", 220],
        [6400, "bright", 220],
        [7100, "hi", 260],
    ],
    gaze: [
        [60, -14, 13, 200],
        [500, 14, 13, 700],
        [PAUSES[0], -14, 13, 160],
        [PAUSES[0] + 400, 15, 13, 700],
        [PAUSES[1], -14, 13, 160],
        [PAUSES[1] + 400, 16, 13, 700],
        [PAUSES[2], 0, 14, 160],
        [5100, 10, -10, 240],
        [6400, 0, 0, 220],
    ],
    blinks: [5080, 6380],
    autoBlink: false,
    move: {
        rot: [[60, 0], [500, -4, "soft"], [1200, 4, "sway"], [1700, -4, "soft"], [2400, 4, "sway"], [2900, -4, "soft"], [3600, 4, "sway"], [3900, 0, "soft"], [5100, 0], [5500, 7, "soft"], [6300, 7], [6900, 0, "settle"]],
        sy: PAUSES.flatMap((at, index): Key[] => [[at - 60, 1 + index * 0.035], [at + 140, 1.05 + index * 0.05, "enter"], [at + 420, 1 + (index + 1) * 0.035, "soft"]]).concat([[4900, 1.105], [5300, 0.93, "soft"], [6000, 1, "settle"]]),
    },
});

export const erasedGulp = defineClip({
    id: "erased.gulp",
    still: 1500,
    state: "erased",
    weight: "uncommon",
    duration: 4600,
    faces: [
        [40, "yawn", 200],
        [420, { open: 1.05, arcL: 0, arcR: 0, size: 1.1, sizeL: 1, sizeR: 1, mw: 15, m1: -10, m2: 18, mx: 0, my: 20 }, 120],
        [960, "notice", 80],
        [1400, { open: 1, arcL: 0, arcR: 0, size: 1.12, sizeL: 1, sizeR: 1, mw: 9, m1: 0, m2: 0, mx: 0, my: 23 }, 140],
        [2300, "sheepish", 220],
        [4100, "hi", 260],
    ],
    gaze: [[40, 0, -6, 180], [960, 0, 13, 90], [2300, -15, -4, 220], [3000, 12, 11, 260], [3900, 0, 0, 220]],
    blinks: [1780, 2970],
    autoBlink: false,
    move: {
        sy: [[40, 1], [420, 1.16, "soft"], [900, 1.18], [1050, 1.04, "enter"], [1400, 1.08, "soft"], [1640, 0.84, "exit"], [1900, 1.05, "enter"], [2400, 1, "settle"]],
        dy: [[1400, 0], [1600, -5, "soft"], [1720, 7, "exit"], [2050, 0, "soft"]],
        rot: [[2300, 0], [2700, -5, "soft"], [3100, 3, "sway"], [3700, 0, "sway"]],
    },
});

registerProp("hard-hat", {
    layer: "front",
    box: [-92, -64, 92, 14],
    draw: () =>
        `<path class="mascot-sky" d="M-66 4C-66 -40 -38 -62 0 -62C38 -62 66 -40 66 4Z"/><path class="mascot-paper" d="M-13 -66H13Q17 -66 17 -60V2H-17V-60Q-17 -66 -13 -66Z"/><path class="mascot-sky" d="M-90 6Q-90 -4 -74 -4Q0 6 74 -4Q90 -4 90 6Q90 14 0 14Q-90 14 -90 6Z"/>`,
});

export const approvalHardHat = defineClip({
    id: "approval.hard-hat",
    still: 2400,
    state: "approval",
    cue: "risk",
    weight: "uncommon",
    duration: 8000,
    loop: [1500, 7100],
    faces: [
        [60, "serious", 220],
        [7300, "hi", 280],
    ],
    gaze: [[60, 0, -14, 180], [900, 0, 0, 200], [1700, 0, 14, 260], [3300, 0, 0, 260], [5000, 0, 14, 260], [6400, 0, 0, 260]],
    blinks: [3280, 4980, 6380],
    autoBlink: false,
    move: {
        k: step(60, 1, 0.88, 7300),
        y: step(60, 0, 8, 7300),
        sy: [[560, 1], [740, 0.87, "enter"], [1200, 1, "settle"], [1700, 1], [2000, 0.965, "soft"], [3200, 0.965], [3500, 1, "soft"], [5000, 1], [5300, 0.965, "soft"], [6300, 0.965], [6600, 1, "soft"]],
    },
    props: [
        {
            id: "hat",
            kind: "hard-hat",
            anchor: "head",
            follow: 0,
            move: {
                x: [[260, 0]],
                y: [[260, -60], [660, 10, "fall"], [740, 17, "enter"], [1100, 10, "settle"], [7300, 10], [7600, -30, "soft"]],
                rot: [[260, 9], [700, -3, "soft"], [1200, 0, "settle"]],
                k: [[260, 0.4], [440, 1, "enter"], [7300, 1], [7600, 0, "exit"]],
                show: shown(260, 7600),
            },
        },
    ],
});

const COUGHS = [700, 1150] as const;

export const approvalAhem = defineClip({
    id: "approval.ahem",
    still: 2600,
    state: "approval",
    cue: "waiting",
    weight: "uncommon",
    duration: 5800,
    faces: [
        [60, "calm", 200],
        ...COUGHS.flatMap((at): [number, "calm" | { open: number; arcL: number; arcR: number; size: number; sizeL: number; sizeR: number; mw: number; m1: number; m2: number; mx: number; my: number }, number][] => [
            [at - 90, { open: 1, arcL: -1, arcR: -1, size: 1, sizeL: 1, sizeR: 1, mw: 8, m1: -6, m2: 7, mx: 5, my: 21 }, 80],
            [at + 130, "calm", 110],
        ]),
        [4100, "bright", 220],
        [5300, "hi", 260],
    ],
    gaze: [[60, 14, -4, 200], [1600, 0, 0, 200], [2150, 0, 15, 260], [3300, 0, 0, 240], [3800, 0, 13, 200], [4300, 0, 0, 220]],
    blinks: [1580, 3280],
    autoBlink: false,
    move: {
        sy: [...COUGHS.flatMap((at): Key[] => [[at - 100, 1], [at, 1.05, "enter"], [at + 80, 0.94, "enter"], [at + 300, 1, "soft"]]), [2100, 1], [2500, 0.95, "soft"], [3200, 0.95], [3600, 1, "soft"]],
        rot: [...COUGHS.flatMap((at): Key[] => [[at - 100, 0], [at + 40, 4, "enter"], [at + 300, 0, "soft"]]), [2100, 0], [2500, 5, "soft"], [4300, 5], [4900, 0, "settle"]],
    },
});

registerProp("medal", {
    layer: "front",
    box: [-82, -48, 82, 36],
    draw: () =>
        `<path class="mascot-warm" d="M-81 -37L-68 -48L-6 -10L-16 4ZM81 -37L68 -48L6 -10L16 4Z"/><circle class="mascot-shade" cy="8" r="27"/><circle class="mascot-paper" cy="8" r="20"/><path class="mascot-good" d="M0 -6L4.4 3L14 4.2L7 11L8.8 20.6L0 16L-8.8 20.6L-7 11L-14 4.2L-4.4 3Z"/>`,
});

const CLASP = 640;

export const doneMedal = defineClip({
    id: "done.medal",
    still: 3400,
    state: "done",
    weight: "uncommon",
    duration: 5200,
    faces: [
        [40, "hope", 160],
        [CLASP, "notice", 90],
        [1300, "effort", 180],
        [2300, "proud", 200],
        [4700, "hi", 260],
    ],
    gaze: [[40, 0, -16, 160], [CLASP, 0, 13, 100], [1300, 9, 12, 200], [2300, 0, 0, 200], [3000, 0, 14, 240], [3600, 0, 0, 220]],
    blinks: [2980, 4600],
    autoBlink: false,
    move: {
        rot: [[CLASP, 0], [1250, 15, "soft"], [1500, 13, "soft"], [2150, -3, "enter"], [2700, 0, "settle"]],
        x: [[CLASP, 0], [1250, 12, "soft"], [1500, 11], [2150, 0, "enter"]],
        sy: [[CLASP - 60, 1], [CLASP + 60, 0.86, "enter"], [1250, 0.95, "settle"], [1500, 0.92, "soft"], [2150, 1.1, "enter"], [3700, 1.07], [4300, 1, "soft"]],
        k: step(40, 1, 0.94, 4200),
        y: step(40, 0, -10, 4200),
    },
    props: [
        {
            id: "medal",
            kind: "medal",
            anchor: "face",
            follow: 0,
            move: {
                x: [[240, 0]],
                y: [[240, -104], [CLASP, 82, "fall"], [CLASP + 80, 90, "enter"], [CLASP + 360, 82, "settle"], [4000, 82], [4300, 96, "soft"]],
                rot: [[CLASP, 0], [1100, -9, "soft"], [1400, 5, "sway"], [1700, -4, "sway"], [2300, 0, "sway"]],
                k: [[240, 0.5], [CLASP - 60, 1, "enter"], [4050, 1], [4300, 0, "exit"]],
                show: shown(240, 4300),
            },
        },
    ],
});

const PIPE = { x: 14, y: 0 } as const;
registerProp("blower", {
    layer: "front",
    box: (level) => [-6, -26, 40 + level * 96, 16],
    draw: () =>
        `<path class="mascot-paper" d="M-4 -6H16V6H-4Z"/><path data-part="tube" class="mascot-line-warm" stroke-width="20" d="M20 0h.1"/><path data-part="dash" class="mascot-line-paper" stroke-width="6" stroke-dasharray="3 17" d="M24 0h.1"/><g data-part="curl"><circle class="mascot-warm" cx="22" cy="-8" r="17"/><circle class="mascot-paper" cx="22" cy="-8" r="7"/></g>`,
    level: (node, value) => {
        const reach = Math.max(0.1, value * 96);
        part(node, "tube")?.setAttribute("d", `M20 0h${reach.toFixed(1)}`);
        part(node, "dash")?.setAttribute("d", `M24 0h${reach.toFixed(1)}`);
        part(node, "curl")?.setAttribute("transform", `translate(${reach.toFixed(1)} 0) translate(22 -8) scale(${(1 - value * 0.45).toFixed(3)}) translate(-22 8)`);
    },
});
const TOOTS = [900, 1900] as const;

export const doneBlower = defineClip({
    id: "done.blower",
    still: 1150,
    state: "done",
    weight: "uncommon",
    duration: 4700,
    faces: [
        [40, "calm", 160],
        ...TOOTS.flatMap((at): [number, "effort" | "blow", number][] => [[at - 180, "effort", 120]]),
        [2900, "cheer", 180],
        [4200, "hi", 260],
    ],
    gaze: [[40, 10, 4, 180], [2900, 0, 0, 200]],
    blinks: [2870],
    autoBlink: false,
    move: {
        x: step(40, 0, -26, 3000),
        k: step(40, 1, 0.92, 3000),
        sy: TOOTS.flatMap((at): Key[] => [[at - 320, 1], [at - 40, 1.12, "soft"], [at + 160, 0.9, "enter"], [at + 520, 0.9], [at + 660, 1, "soft"]]),
        rot: [...TOOTS.flatMap((at): Key[] => [[at - 320, 0], [at - 40, -6, "soft"], [at + 160, 6, "enter"], [at + 520, 6], [at + 660, 0, "soft"]]), ...wave(3000, 4, 140, 6, 0, 0.6)],
    },
    props: [
        {
            id: "blower",
            kind: "blower",
            anchor: "face",
            follow: 0,
            move: {
                x: [[220, PIPE.x + 26], [560, PIPE.x, "enter"], [2720, PIPE.x], [2920, PIPE.x + 40, "soft"]],
                y: [[220, 70], [560, 34, "enter"], [2720, 34], [2920, 90, "fall"]],
                rot: [[220, 30], [560, 0, "enter"], ...TOOTS.flatMap((at): Key[] => [[at, 0], [at + 160, -8, "enter"], [at + 520, -6], [at + 660, 0, "soft"]]), [2720, 0], [2920, 60, "fall"]],
                k: [[220, 0], [440, 1, "enter"], [2760, 1], [2920, 0, "exit"]],
                level: TOOTS.flatMap((at): Key[] => [[at, 0], [at + 160, 1, "enter"], ...Array.from({ length: 5 }, (_, index): Key => [at + 220 + index * 60, index % 2 ? 1 : 0.94, "sway"]), [at + 660, 0, "soft"]]),
            },
        },
    ],
});

const STEPS = [
    { id: "second", x: -62, height: 34, at: 200 },
    { id: "first", x: 0, height: 62, at: 380 },
    { id: "third", x: 62, height: 22, at: 560 },
] as const;
registerProp("riser", {
    layer: "front",
    box: (level) => [-31, -level, 31, 0],
    draw: () => `<path data-part="block" class="mascot-main" d="M0 0Z"/><path data-part="top" class="mascot-paper" d="M0 0Z"/>`,
    level: (node, value) => {
        const height = Math.max(0.1, value);
        part(node, "block")?.setAttribute("d", `M-30 0V${-height}H30V0Z`);
        part(node, "top")?.setAttribute("d", height < 12 ? "M0 0Z" : `M-31 ${-height}H31V${-height + 10}H-31Z`);
    },
});
registerProp("star-badge", { layer: "front", leave: "fade", box: [-14, -14, 14, 14], draw: () => `<path class="mascot-good" d="M0 -14L4.4 -5L14 -3.8L7 3L8.8 12.6L0 8L-8.8 12.6L-7 3L-14 -3.8L-4.4 -5Z"/>` });
const BITS = [
    ["mascot-warm", -96, -90],
    ["mascot-sky", -58, -146],
    ["mascot-good", 0, -166],
    ["mascot-paper", 56, -148],
    ["mascot-warm", 98, -96],
] as const;
for (const colour of ["mascot-warm", "mascot-sky", "mascot-good", "mascot-paper"]) {
    registerProp(`bit-${colour}`, { layer: "back", leave: "fade", box: [-9, -9, 9, 9], draw: () => `<rect class="${colour}" x="-8" y="-5" width="16" height="10" rx="3"/>` });
}
export const confetti = (at: number, from: { x: number; y: number }, reach = 1): PropUse[] =>
    BITS.map(([colour, x, y], index) => ({
        id: `bit-${at}-${index}`,
        kind: `bit-${colour}`,
        move: {
            x: [[at, from.x], [at + 420, x * reach, "rise"], [at + 1700, x * reach * 1.12, "sway"]],
            y: [[at, from.y], [at + 420, y, "rise"], [at + 1700, 60, "fall"]],
            rot: [[at, 0], [at + 1700, (index % 2 ? -1 : 1) * 420, "linear"]],
            k: [[at, 0.5], [at + 200, 1, "enter"]],
            show: [[at - 1, 0], [at, 1, "hold"], [at + 1400, 1], [at + 1700, 0]],
        },
    }));

const SECOND = 1500;
const FIRST = 2500;

export const donePodium = defineClip({
    id: "done.podium",
    still: 3900,
    state: "done",
    cue: "spree",
    weight: "rare",
    duration: 6900,
    faces: [
        [40, "calm", 160],
        [600, "hope", 200],
        [SECOND - 200, "effort", 120],
        [SECOND + 320, "bright", 160],
        [FIRST - 200, "effort", 120],
        [FIRST + 320, "cheer", 160],
        [4300, "proud", 220],
        [6400, "hi", 260],
    ],
    gaze: [[40, 0, 13, 160], [SECOND - 260, -6, 12, 160], [SECOND + 400, 10, -5, 200], [FIRST + 300, 0, 0, 160]],
    blinks: [4280, 6300],
    autoBlink: false,
    move: {
        k: [[40, 1], [480, 0.76, "soft"], [5500, 0.76], [5960, 1, "soft"]],
        x: [[480, 0], [SECOND, 0], [SECOND + 320, -58, "linear"], [FIRST, -58], [FIRST + 340, 0, "linear"]],
        y: [
            [100, 0],
            [420, -80, "rise"],
            [SECOND - 100, -80],
            [SECOND, -88, "soft"],
            [SECOND + 320, -30, "fall"],
            [FIRST, -30],
            [FIRST + 190, -112, "rise"],
            [FIRST + 340, -58, "fall"],
            [3700, -58],
            [3860, -78, "rise"],
            [4020, -58, "fall"],
            [5500, -58],
            [5800, 0, "fall"],
        ],
        sy: [[120, 1.08, "soft"], [500, 1, "soft"], [SECOND + 280, 1.06, "soft"], [SECOND + 390, 0.82, "enter"], [SECOND + 760, 1, "settle"], [FIRST - 170, 1], [FIRST - 10, 0.85, "soft"], [FIRST + 120, 1.12, "enter"], [FIRST + 310, 1.04, "soft"], [FIRST + 420, 0.8, "enter"], [FIRST + 860, 1, "settle"], [5760, 1.05, "soft"], [5880, 0.86, "enter"], [6300, 1, "settle"]].map((key, index): Key => (index === 0 ? [100, 1] : (key as unknown as Key))),
        rot: [...wave(FIRST + 700, 3, 150, 5, 0, 0.4), [4500, 0], [4760, 12, "soft"], [5100, 12], [5400, 0, "soft"]],
    },
    props: [
        ...STEPS.map(({ id, x, height, at }): PropUse => ({
            id,
            kind: "riser",
            move: {
                x: [[0, x]],
                y: [[0, 88]],
                level: [[at, 0], [at + 300, height + 7, "enter"], [at + 460, height, "soft"], [5600, height], [5860, 0, "exit"]],
                show: shown(at, 5860),
            },
        })),
        { id: "badge", kind: "star-badge", move: { x: [[0, 0]], y: [[0, 60]], k: [[FIRST + 420, 0], [FIRST + 700, 1, "spring"], [5400, 1], [5580, 0, "exit"]] } },
        ...confetti(FIRST + 360, { x: 0, y: -40 }),
    ],
});

registerProp("plaster", {
    layer: "front",
    box: [-36, -13, 36, 13],
    draw: () => `<rect class="mascot-paper" x="-36" y="-13" width="72" height="26" rx="13"/><rect class="mascot-warm" x="-13" y="-13" width="26" height="26"/><path class="mascot-line-paper" stroke-width="5" d="M-5 -5h.01M5 -5h.01M-5 5h.01M5 5h.01"/>`,
});

const PAT = 1500;

export const errorBandage = defineClip({
    id: "error.bandage",
    still: 2600,
    state: "error",
    weight: "uncommon",
    duration: 5600,
    faces: [
        [0, "notice", 90],
        [450, "grimace", 160],
        [PAT, "effort", 80],
        [PAT + 500, "doubt", 200],
        [2900, "sheepish", 200],
        [3600, "bright", 200],
        [5100, "hi", 260],
    ],
    gaze: [[450, 0, 6, 160], [PAT + 500, 14, -17, 200], [2900, 0, 0, 200]],
    blinks: [2880, 5000],
    autoBlink: false,
    move: {
        rot: [[0, 0], [160, -9, "enter"], [500, -6, "soft"], ...wave(501, 4, 90, 3, -6).slice(1), [PAT - 60, -6], [PAT + 70, 8, "enter"], [PAT + 600, 0, "settle"], [3400, 0], [3600, -4, "soft"], [3900, 0, "settle"]],
        sy: [[0, 1], [220, 0.84, "soft"], [760, 0.94, "settle"], [PAT - 60, 0.94], [PAT + 60, 0.84, "enter"], [PAT + 600, 1, "settle"], [3500, 1], [3700, 0.91, "soft"], [3880, 1.08, "enter"], [4400, 1, "settle"]],
        x: [[0, 0], [130, 8, "enter"], [260, -6, "soft"], [420, 0, "soft"]],
    },
    props: [
        {
            id: "plaster",
            kind: "plaster",
            anchor: "face",
            follow: 0,
            move: {
                x: [[1050, 110], [PAT, 38, "exit"]],
                y: [[1050, -110], [PAT, -36, "exit"]],
                rot: [[1050, 120], [PAT, 24, "exit"], [PAT + 1500, 24], [PAT + 1700, 31, "soft"], [PAT + 2000, 27, "settle"]],
                k: [[1050, 0], [1250, 1.1, "enter"], [PAT, 1], [PAT + 80, 1.12, "enter"], [PAT + 400, 1, "settle"], [4900, 1], [5150, 0, "exit"]],
                stretch: [[PAT, 1], [PAT + 60, 0.8, "enter"], [PAT + 400, 1, "settle"]],
            },
        },
    ],
});

const LINK = 1000;

export const onlineBack = defineClip({
    id: "online.back",
    still: 2500,
    state: "online",
    weight: "uncommon",
    duration: 5400,
    faces: [
        [40, "hope", 180],
        [LINK + 760, "notice", 100],
        [2300, { open: 1, arcL: -1, arcR: -1, size: 1, sizeL: 1, sizeR: 1, mw: 8, m1: -4, m2: 8, mx: 0, my: 22 }, 240],
        [3300, "cheer", 200],
        [4900, "hi", 260],
    ],
    gaze: [[40, 0, -17, 180], [2300, 0, 3, 240], [3300, 0, 0, 200]],
    blinks: [4800],
    autoBlink: false,
    move: {
        k: step(40, 1, 0.86, 4200),
        y: step(40, 0, 8, 4200),
        sy: [...[0, 1, 2, 3].flatMap((index): Key[] => [[LINK + index * 260 - 20, 1 + index * 0.02], [LINK + index * 260 + 90, 1.05 + index * 0.025, "enter"], [LINK + index * 260 + 200, 1.02 + index * 0.02, "soft"]]), [2250, 1.1, "soft"], [2900, 0.88, "sway"], [3300, 0.9], [3700, 1, "settle"]],
        rot: wave(3350, 4, 150, 6, 0, 0.6),
    },
    props: [
        {
            id: "signal",
            kind: "signal",
            anchor: "head",
            follow: 0,
            move: {
                ...swell(300, 4100, 0.95),
                x: [[300, 0]],
                y: [[300, -10]],
                level: [0, 1, 2, 3].flatMap((index): Key[] => [[LINK + index * 260, index], [LINK + index * 260 + 1, index + 1, "hold"]]),
                rot: [[3350, 0], ...wave(3351, 4, 150, 3).slice(1)],
            },
        },
    ],
});

const DAZE = { from: 1000, to: 3400 } as const;
const ORBIT = 760;
const dazed = (time: number) => ((time - DAZE.from) / ORBIT) * 2 * Math.PI;
const ebb = (time: number) => Math.min(1, (time - DAZE.from) / 300) * Math.min(1, (DAZE.to - time) / 500);

registerProp("whirl", {
    layer: "front",
    leave: "fade",
    box: [-12, -12, 12, 12],
    draw: () => `<path class="mascot-sky" d="M0 -13Q3 -3 13 0Q3 3 0 13Q-3 3 -13 0Q-3 -3 0 -13Z"/>`,
});

export const dizzySwirl = defineClip({
    id: "dizzy.swirl",
    still: 2000,
    state: "dizzy",
    weight: "uncommon",
    duration: 5400,
    faces: [
        [0, "grimace", 70],
        [180, "cheer", 110],
        [640, "doubt", 160],
        [DAZE.from, { open: 1, arcL: 0, arcR: 0, size: 1.12, sizeL: 1.25, sizeR: 0.8, mw: 15, m1: -6, m2: 6, mx: 0, my: 21 }, 160],
        [DAZE.to + 60, "effort", 120],
        [4050, "cheer", 180],
        [4900, "hi", 260],
    ],
    gaze: [[640, 0, 0, 160]],
    blinks: [900, 4820],
    autoBlink: false,
    move: {
        dx: [[DAZE.from, 0], ...bake(DAZE.from + 34, DAZE.to, 34, (time) => 13 * Math.sin(dazed(time)) * ebb(time))],
        dy: [[DAZE.from, 0], ...bake(DAZE.from + 34, DAZE.to, 34, (time) => -9 * Math.cos(dazed(time)) * ebb(time))],
        rot: [[0, 0], [90, -6, "soft"], [240, 6, "sway"], [420, -4, "sway"], [640, 0, "soft"], [DAZE.from, 0], ...bake(DAZE.from + 40, DAZE.to, 40, (time) => 10 * Math.sin(dazed(time) - 0.8) * ebb(time)), ...[0, 1, 2, 3, 4].map((index): Key => [DAZE.to + 120 + index * 90, (index % 2 ? 8 : -8) * (1 - index * 0.16), "sway"]), [4050, 0, "settle"]],
        x: [[DAZE.from, 0], ...bake(DAZE.from + 40, DAZE.to, 40, (time) => 12 * Math.sin(dazed(time) - 0.8) * ebb(time))],
        sy: [[0, 1], [100, 0.86, "soft"], [240, 1.06, "soft"], [500, 1, "settle"], [DAZE.from, 1], ...bake(DAZE.from + 40, DAZE.to, 40, (time) => 1 - 0.05 * ebb(time) + 0.03 * Math.sin(dazed(time) * 2) * ebb(time)), [4100, 1], [4240, 0.93, "soft"], [4600, 1, "settle"]],
        k: [[600, 1], [DAZE.from + 100, 0.92, "soft"], [DAZE.to, 0.92], [4000, 1, "soft"]],
    },
    props: [0, 1, 2].map((index): PropUse => {
        const phase = (time: number) => dazed(time) * 0.8 + (index * 2 * Math.PI) / 3;
        return {
            id: `whirl-${index}`,
            kind: "whirl",
            anchor: "head",
            follow: 0,
            move: {
                x: bake(DAZE.from, DAZE.to + 200, 40, (time) => 76 * Math.sin(phase(time))),
                y: bake(DAZE.from, DAZE.to + 200, 40, (time) => -22 + 15 * Math.cos(phase(time))),
                k: [[DAZE.from, 0], [DAZE.from + 260, 1, "enter"], [DAZE.to, 1], [DAZE.to + 200, 0, "exit"]],
            },
        };
    }),
});

const TURN = 260;
const about = (at: number, away: boolean): { wide: Key[]; veil: Key[] } => ({
    wide: [[at, 1], [at + TURN, 0.07, "exit"], [at + TURN * 2, 1, "enter"]],
    veil: [[at + TURN - 1, away ? 1 : 0], [at + TURN, away ? 0 : 1, "hold"]],
});
const glance = (at: number, stay: number): { wide: Key[]; veil: Key[] } => ({
    wide: [[at, 1], [at + 200, 0.1, "exit"], [at + 420, 0.62, "enter"], [at + 420 + stay, 0.62], [at + 600 + stay, 0.1, "exit"], [at + 820 + stay, 1, "enter"]],
    veil: [[at + 199, 0], [at + 200, 1, "hold"], [at + 599 + stay, 1], [at + 600 + stay, 0, "hold"]],
});
const AWAY = about(450, true);
const PEEK = glance(2400, 700);
const BACK = about(5000, false);

export const sulkBack = defineClip({
    id: "sulk.back",
    still: 200,
    state: "sulk",
    weight: "rare",
    duration: 7800,
    faces: [
        [0, "serious", 90],
        [2500, "doubt", 60],
        [4300, "sheepish", 100],
        [5000 + TURN + 40, "serious", 60],
        [5900, "wink", 180],
        [6300, "cheer", 180],
        [7300, "hi", 260],
    ],
    gaze: [[0, 0, 0, 90], [2450, 22, -2, 60], [4300, 0, 0, 100]],
    blinks: [5850, 7200],
    autoBlink: false,
    move: {
        wide: [...AWAY.wide, ...PEEK.wide, ...BACK.wide],
        veil: [...AWAY.veil, ...PEEK.veil, ...BACK.veil],
        rot: [[1050, 0], [1250, -7, "enter"], [2300, -7], [2500, 0, "soft"], [4000, 0], [4150, -5, "enter"], [4800, 0, "soft"], ...wave(6350, 5, 130, 6, 0, 0.7)],
        sy: [[0, 1], [130, 0.86, "enter"], [420, 1.02, "soft"], [1100, 1.02], [1260, 1.09, "soft"], [1420, 0.9, "enter"], [1900, 1, "settle"], [3950, 1], [4100, 1.08, "soft"], [4260, 0.9, "enter"], [4750, 1, "settle"], [4900, 1], [5250, 1.08, "soft"], [5560, 0.88, "enter"], [6000, 1, "settle"]],
        y: hop(6350, 12, 0, 110),
    },
});

export default [listeningLong, erasedGulp, approvalHardHat, approvalAhem, doneMedal, doneBlower, donePodium, errorBandage, onlineBack, dizzySwirl, sulkBack];
