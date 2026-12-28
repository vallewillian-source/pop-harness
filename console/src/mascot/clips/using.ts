import { defineClip, type Key, type PropUse } from "../clip";
import { clamp } from "../ease";
import { registerProp } from "../props";
import { fall, hop, part, step } from "./kit";

const FLOOR = 88;

const swell = (at: number, out: number, size = 1): PropUse["move"] => ({
    k: [[at, 0], [at + 280, size, "enter"], [out, size], [out + 280, 0, "exit"]],
    stretch: [[at + 160, 1.16], [at + 320, 0.9, "soft"], [at + 620, 1, "settle"]],
});

registerProp("machine", {
    layer: "back",
    box: [-46, -180, 46, 0],
    draw: () =>
        `<rect class="mascot-shade" x="-46" y="-180" width="92" height="180" rx="16"/><rect class="mascot-main" x="-34" y="-168" width="68" height="68" rx="14"/><path class="mascot-line-main" stroke-width="9" d="M-20 -26H20"/><circle data-part="lamp" class="mascot-warm" cy="-64" r="16"/>`,
    level: (node, value) => part(node, "lamp")?.setAttribute("class", value > 0.5 ? "mascot-good" : "mascot-warm"),
});

registerProp("nut", {
    layer: "front",
    box: [-28, -28, 28, 28],
    draw: () => `<path class="mascot-paper" stroke="var(--mascot-paper)" stroke-width="6" stroke-linejoin="round" d="M22 0L11 19H-11L-22 0L-11 -19H11Z"/><circle class="mascot-ink" r="10"/>`,
});

registerProp("wrench", {
    layer: "front",
    box: [-136, -36, 38, 36],
    draw: () =>
        `<path class="mascot-line-ink" style="stroke:#6f7c87" stroke-width="24" d="M-124 0H-38"/><path fill="none" stroke="#6f7c87" stroke-width="16" stroke-linecap="round" d="M18 -21A28 28 0 1 0 18 21"/><path fill="none" stroke="#a9b5be" stroke-width="7" stroke-linecap="round" d="M-122 0H-48"/>`,
});

const TURNS = [1750, 2900, 4050];
const TURN = 25;

export const usingWrench = defineClip({
    id: "using.wrench",
    still: 1700,
    state: "using",
    weight: "common",
    topic: "settings",
    duration: 7000,
    faces: [
        [60, "calm", 200],
        [760, "effort", 90],
        [1080, "serious", 200],
        ...TURNS.flatMap((at): [number, "effort" | "serious", number][] => [
            [at - 280, "effort", 180],
            [at + 330, "serious", 200],
        ]),
        [4700, "proud", 180],
        [6500, "hi", 260],
    ],
    gaze: [
        [100, 15, -8, 200],
        [1100, 13, -14, 200],
        [1900, 13, -14, 200],
        [4720, 13, 4, 240],
        [6350, 0, 0, 220],
    ],
    blinks: [2450],
    autoBlink: false,
    move: {
        k: step(100, 1, 0.74, 5900),
        x: step(100, 0, -62, 5900),
        y: [...hop(TURNS[0] as number, 54, 0, 210), ...hop(TURNS[1] as number, 54, 0, 210), ...hop(TURNS[2] as number, 54, 0, 210)],
        sy: [
            [660, 1],
            [760, 0.84, "enter"],
            [1150, 1, "settle"],
            ...TURNS.flatMap((at): Key[] => [
                [at - 300, 1],
                [at - 20, 0.78, "soft"],
                [at + 120, 1.12, "enter"],
                [at + 390, 1.04, "soft"],
                [at + 480, 0.86, "enter"],
                [at + 820, 1, "settle"],
            ]),
        ],
        rot: [[4700, 0], [4900, 6, "soft"], [5150, -4, "sway"], [5450, 0, "settle"]],
    },
    props: [
        {
            id: "machine",
            kind: "machine",
            move: {
                ...swell(200, 5950),
                x: [[200, 104]],
                y: [[200, FLOOR]],
                rot: [
                    ...Array.from({ length: 9 }, (_, index): Key => [900 + index * 110, index % 2 ? -1.6 : 1.6, "sway"]),
                    ...Array.from({ length: 6 }, (_, index): Key => [2250 + index * 110, index % 2 ? -1.1 : 1.1, "sway"]),
                    ...Array.from({ length: 6 }, (_, index): Key => [3400 + index * 110, index % 2 ? -0.6 : 0.6, "sway"]),
                    [4060, 0, "sway"],
                ],
                level: [[4259, 0], [4260, 1, "hold"]],
            },
        },
        {
            id: "nut",
            kind: "nut",
            move: {
                x: [[260, 104]],
                y: [[260, -46]],
                k: [[330, 0], [560, 1, "enter"], [5880, 1], [6080, 0, "exit"]],
                rot: TURNS.flatMap((at, index): Key[] => [[at, index * TURN], [at + 210, (index + 1) * TURN, "rise"]]),
            },
        },
        {
            id: "wrench",
            kind: "wrench",
            move: {
                x: [[400, 104]],
                y: [[400, -114], [700, -46, "fall"], [5700, -46], [5860, -74, "rise"], [6120, 10, "fall"]],
                rot: [
                    [400, 14],
                    [700, 0, "soft"],
                    ...TURNS.flatMap((at): Key[] => [[at, 0], [at + 210, TURN, "rise"], [at + 420, 0, "fall"], [at + 500, 3, "soft"], [at + 600, 0, "soft"]]),
                    [5700, 0],
                    [6120, -50, "soft"],
                ],
                k: [[400, 0], [580, 1, "enter"], [5860, 1], [6120, 0, "exit"]],
            },
        },
    ],
});

const ROWS = [-34, -84, -134];

registerProp("switches", {
    layer: "front",
    box: [-46, -168, 46, 0],
    draw: () =>
        `<rect class="mascot-shade" x="-46" y="-168" width="92" height="168" rx="16"/>${ROWS.map(
            (y, index) =>
                `<rect data-part="track-${index}" class="mascot-ink" x="-34" y="${y - 18}" width="68" height="36" rx="18"/><circle data-part="knob-${index}" class="mascot-paper" cx="-16" cy="${y}" r="13"/>`,
        ).join("")}`,
    level: (node, value) =>
        ROWS.forEach((_, index) => {
            const on = clamp(value - index);
            part(node, `knob-${index}`)?.setAttribute("cx", (-16 + 32 * on).toFixed(1));
            part(node, `track-${index}`)?.setAttribute("class", on > 0.5 ? "mascot-good" : "mascot-ink");
        }),
});

const FLIPS = [1500, 2700, 3900];
const FLIP_HEIGHT = [0, -44, -88];

export const usingSwitches = defineClip({
    id: "using.switches",
    still: 3400,
    state: "using",
    weight: "common",
    duration: 6700,
    faces: [
        [60, "calm", 200],
        ...FLIPS.flatMap((at): [number, "effort" | "bright", number][] => [
            [at - 120, "effort", 120],
            [at + 300, "bright", 180],
        ]),
        [4700, "proud", 200],
        [6200, "hi", 260],
    ],
    gaze: [
        [100, 15, 6, 200],
        [900, 15, 10, 200],
        [2050, 15, -4, 200],
        [3250, 15, -15, 200],
        [4720, 13, -4, 240],
        [6050, 0, 0, 220],
    ],
    blinks: [1100, 2350],
    autoBlink: false,
    move: {
        k: step(100, 1, 0.72, 5600),
        x: [
            [100, 0],
            [560, -70, "soft"],
            ...FLIPS.flatMap((at): Key[] => [
                [at - 260, -70],
                [at - 90, -84, "soft"],
                [at + 60, -24, "exit"],
                [at + 400, -70, "rise"],
            ]),
            [5600, -70],
            [6080, 0, "soft"],
        ],
        y: FLIPS.flatMap((at, index): Key[] => {
            const top = FLIP_HEIGHT[index] as number;
            return top === 0 ? [] : [[at - 170, 0], [at + 60, top, "rise"], [at + 330, 0, "fall"]];
        }),
        rot: FLIPS.flatMap((at): Key[] => [
            [at - 260, 0],
            [at - 90, -9, "soft"],
            [at + 60, 13, "exit"],
            [at + 200, -7, "soft"],
            [at + 560, 0, "settle"],
        ]),
        sy: FLIPS.flatMap((at, index): Key[] => [
            [at - 420, 1],
            [at - 170, index === 0 ? 0.94 : 0.8, "soft"],
            [at - 20, 1.08, "enter"],
            [at + 70, 1.12, "soft"],
            [at + 330, 1.02, "soft"],
            [at + 410, 0.88, "enter"],
            [at + 700, 1, "settle"],
        ]),
    },
    props: [
        {
            id: "switches",
            kind: "switches",
            move: {
                ...swell(200, 5650),
                x: [[200, 100]],
                y: [[200, FLOOR]],
                rot: FLIPS.flatMap((at, index): Key[] => [[at + 50, 0], [at + 150, 3 + index * 1.5, "enter"], [at + 330, -1.5, "soft"], [at + 520, 0, "soft"]]),
                level: FLIPS.flatMap((at, index): Key[] => [[at + 50, index], [at + 170, index + 1, "enter"]]),
            },
        },
    ],
});

const TONES = ["sky", "warm", "good"] as const;
const cardTops = (spread: number) => [0, 1, 2].map((index) => -134 + index * 50 + (2 - index) * 18 * (1 - spread));

registerProp("flow", {
    layer: "front",
    box: (level) => [-44, -137 + 36 * (1 - clamp(level)), 44, 2],
    draw: () =>
        `<path data-part="wire" class="mascot-line-shade" stroke-width="10"/>${TONES.map(
            (tone, index) =>
                `<g data-part="card-${index}"><rect class="mascot-${tone}" x="-42" width="84" height="34" rx="11"/><rect class="mascot-paper" x="-30" y="10" width="14" height="14" rx="5"/><path class="mascot-line-paper" stroke-width="9" d="M-2 17H26"/></g>`,
        ).join("")}<circle data-part="pulse" class="mascot-lit" stroke="#a86f00" stroke-width="5" r="12" visibility="hidden"/>`,
    level: (node, value) => {
        const tops = cardTops(clamp(value));
        const travel = clamp(value - 1);
        const along = travel * 2;
        const at = -117 + travel * 100;
        tops.forEach((top, index) => {
            const near = travel > 0 && travel < 1 ? Math.max(0, 1 - Math.abs(along - index) * 3) : 0;
            part(node, `card-${index}`)?.setAttribute("transform", `translate(0 ${(top + 17).toFixed(1)}) scale(${(1 + near * 0.05).toFixed(3)}) translate(0 -17)`);
        });
        part(node, "wire")?.setAttribute("d", `M0 ${((tops[0] as number) + 30).toFixed(1)}V${((tops[2] as number) + 8).toFixed(1)}`);
        const pulse = part(node, "pulse");
        const hidden = travel <= 0.001 || travel >= 0.999;
        pulse?.setAttribute("visibility", hidden ? "hidden" : "visible");
        pulse?.setAttribute("cy", at.toFixed(1));
    },
});

export const usingBlocks = defineClip({
    id: "using.blocks",
    still: 3100,
    state: "using",
    weight: "common",
    topic: "flow",
    duration: 7000,
    faces: [
        [60, "notice", 180],
        [900, "think", 200],
        [1700, "effort", 140],
        [2150, "bright", 200],
        [3180, "effort", 140],
        [3650, "notice", 160],
        [4900, "cheer", 180],
        [5700, "bright", 200],
        [6500, "hi", 260],
    ],
    gaze: [
        [60, 15, -14, 160],
        [560, 15, 9, 160],
        [2150, 14, -9, 260],
        [3650, 14, -14, 160],
        [3950, 15, 13, 850],
        [5700, 10, 0, 220],
        [6350, 0, 0, 220],
    ],
    blinks: [1350, 2700],
    autoBlink: false,
    move: {
        k: step(100, 1, 0.72, 5900),
        x: [
            [100, 0],
            [560, -66, "soft"],
            [1650, -66],
            [1850, -78, "soft"],
            [2010, -32, "exit"],
            [2400, -66, "rise"],
            [3200, -66],
            [3420, 4, "soft"],
            [3640, 0, "soft"],
            [3900, -66, "soft"],
            [5900, -66],
            [6380, 0, "soft"],
        ],
        y: [[3180, 0], [3400, -122, "rise"], [3520, -104, "fall"], [3620, -122, "rise"], [3900, 0, "fall"], [4980, 0], [5130, -22, "rise"], [5280, 0, "fall"]],
        rot: [[1650, 0], [1850, -7, "soft"], [2010, 12, "exit"], [2500, 0, "settle"], [3200, 0], [3420, 10, "soft"], [3640, 0, "soft"], [3900, -6, "soft"], [4300, 3, "soft"], [5400, 0, "soft"]],
        sy: [
            [620, 1],
            [720, 0.93, "enter"],
            [1000, 1, "settle"],
            [2960, 1],
            [3160, 0.74, "soft"],
            [3260, 1.1, "enter"],
            [3400, 1, "soft"],
            [3530, 0.82, "enter"],
            [3660, 1.08, "enter"],
            [3880, 1.04, "soft"],
            [3970, 0.8, "enter"],
            [4450, 1, "settle"],
            [4850, 0.9, "soft"],
            [5020, 1.08, "enter"],
            [5270, 1.02, "soft"],
            [5360, 0.9, "enter"],
            [5700, 1, "settle"],
        ],
    },
    props: [
        {
            id: "flow",
            kind: "flow",
            move: {
                x: [[260, 104], [2000, 104], [2090, 107, "enter"], [2500, 104, "settle"]],
                y: fall(260, -20, FLOOR, 14, 330),
                k: [[260, 0], [470, 1, "enter"], [5950, 1], [6230, 0, "exit"]],
                rot: [[260, -14], [600, 0, "soft"], [2000, 0], [2110, 4, "enter"], [2500, 0, "settle"]],
                stretch: [[3500, 1], [3560, 0.9, "enter"], [3950, 1, "settle"], [4860, 1], [4960, 0.94, "enter"], [5300, 1, "settle"]],
                level: [[2020, 0], [2420, 1, "spring"], [3560, 1], [4860, 2, "sway"]],
            },
        },
    ],
});

registerProp("socket", {
    layer: "front",
    box: [-38, -118, 38, 0],
    draw: () =>
        `<rect class="mascot-shade" x="-13" y="-46" width="26" height="46" rx="8"/><rect class="mascot-main" x="-38" y="-118" width="76" height="84" rx="17"/><path class="mascot-line-ink" stroke-width="11" d="M-24 -87H-10M-24 -63H-10"/><circle data-part="lamp" class="mascot-warm" cx="18" cy="-76" r="12"/>`,
    level: (node, value) => part(node, "lamp")?.setAttribute("class", value > 0.5 ? "mascot-good" : "mascot-warm"),
});

registerProp("cable-plug", {
    layer: "back",
    box: [-150, -28, 32, 62],
    draw: () =>
        `<path class="mascot-line-ink" style="stroke:#59656f" stroke-width="11" d="M-32 0C-70 0 -72 56 -144 56"/><path class="mascot-line-paper" stroke="#cfd6db" style="stroke:#a9b5be" stroke-width="10" d="M0 -12H26M0 12H26"/><rect class="mascot-warm" x="-36" y="-26" width="42" height="52" rx="13"/>`,
});

export const usingPlug = defineClip({
    id: "using.plug",
    still: 1500,
    state: "using",
    weight: "common",
    topic: "channel",
    duration: 6800,
    faces: [
        [60, "calm", 200],
        [1300, "effort", 150],
        [1700, "grimace", 110],
        [2200, "doubt", 200],
        [3050, "effort", 150],
        [3520, "notice", 80],
        [4150, "cheer", 200],
        [5400, "bright", 200],
        [6250, "hi", 260],
    ],
    gaze: [
        [100, 15, 9, 200],
        [2200, 16, 3, 180],
        [2600, 14, 12, 160],
        [3560, 0, -4, 90],
        [4150, 13, 3, 200],
        [6100, 0, 0, 220],
    ],
    blinks: [1000, 2480],
    autoBlink: false,
    move: {
        k: step(100, 1, 0.74, 5650),
        x: [
            [100, 0],
            [560, -72, "soft"],
            [1200, -72],
            [1420, -86, "soft"],
            [1640, -42, "exit"],
            [1820, -84, "enter"],
            [2200, -72, "soft"],
            [2950, -72],
            [3250, -88, "soft"],
            [3460, -34, "exit"],
            ...Array.from({ length: 8 }, (_, index): Key => [3520 + index * 45, index % 2 ? -37 : -31, "soft"]),
            [4300, -62, "settle"],
            [5650, -62],
            [6130, 0, "soft"],
        ],
        rot: [[1200, 0], [1420, -7, "soft"], [1640, 10, "exit"], [1830, -8, "enter"], [2250, 0, "settle"], [2950, 0], [3250, -9, "soft"], [3460, 12, "exit"], [3560, 6, "soft"], [4300, 0, "settle"]],
        y: [[3500, 0], [3620, -16, "rise"], [3760, 0, "fall"], [4300, 0], [4430, -16, "rise"], [4560, 0, "fall"]],
        sy: [
            [1640, 1],
            [1720, 1.12, "enter"],
            [2100, 1, "settle"],
            [3480, 1],
            [3580, 1.17, "enter"],
            [3880, 1.13, "soft"],
            [4240, 0.9, "soft"],
            [4380, 1.06, "enter"],
            [4630, 0.92, "soft"],
            [4950, 1, "settle"],
        ],
    },
    props: [
        {
            id: "plug",
            kind: "cable-plug",
            move: {
                x: [
                    [220, -40],
                    [620, 20, "enter"],
                    [1200, 20],
                    [1420, 12, "soft"],
                    [1640, 51, "exit"],
                    [1830, 16, "enter"],
                    [2950, 20, "soft"],
                    [3250, 12, "soft"],
                    [3450, 72, "exit"],
                    [5700, 72],
                    [5950, -40, "exit"],
                ],
                y: [[220, 26], [1200, 26], [1640, 0, "soft"], [1740, -12, "rise"], [2000, 26, "fall"], [2950, 26], [3250, 13, "soft"]],
                rot: [[220, 0], [1400, 0], [1640, -12, "soft"], [1760, -28, "enter"], [2050, 0, "settle"]],
                k: [[220, 0.4], [560, 1, "enter"], [5700, 1], [5950, 0.4, "exit"]],
                show: [[219, 0], [220, 1, "hold"], [5949, 1], [5950, 0, "hold"]],
            },
        },
        {
            id: "socket",
            kind: "socket",
            move: {
                ...swell(260, 5700),
                x: [[260, 113]],
                y: [[260, FLOOR]],
                rot: [[1650, 0], [1740, 6, "enter"], [2100, 0, "settle"], [3450, 0], [3530, 5, "enter"], [3950, 0, "settle"]],
                level: [[3479, 0], [3480, 1, "hold"]],
            },
        },
    ],
});

const DIGITS = ["M-9 -20H12L-3 20", "M0 -1A11 10 0 1 0 0 -21A11 10 0 1 0 0 -1A13 11 0 1 0 0 21A13 11 0 1 0 0 -1Z", "M9 -4A11 10 0 1 1 11 -9C12 6 8 16 -4 20"];

registerProp("calendar", {
    layer: "front",
    box: [-46, -126, 46, 0],
    draw: () =>
        `<rect class="mascot-shade" x="-46" y="-110" width="92" height="110" rx="14"/><rect class="mascot-paper" x="-38" y="-96" width="76" height="88" rx="8"/><path class="mascot-warm" d="M-46 -84V-98Q-46 -114 -30 -114H30Q46 -114 46 -98V-84Z"/><path class="mascot-line-ink" stroke-width="9" d="M-20 -120V-106M20 -120V-106"/>${DIGITS.map((d, index) => `<path data-part="day-${index}" class="mascot-line-ink" stroke-width="9" d="${d}" transform="translate(0 -45)"/>`).join("")}<circle data-part="ring" class="mascot-line-good" stroke-width="8" cy="-45" r="31" pathLength="100" stroke-dasharray="0 200" transform="rotate(-90 0 -45)"/>`,
    level: (node, value) => {
        const day = Math.min(2, Math.floor(value + 0.001));
        DIGITS.forEach((_, index) => part(node, `day-${index}`)?.setAttribute("visibility", index === day ? "visible" : "hidden"));
        const ring = clamp(value - 2) * 100;
        part(node, "ring")?.setAttribute("stroke-dasharray", `${ring.toFixed(1)} 200`);
        part(node, "ring")?.setAttribute("visibility", ring < 0.6 ? "hidden" : "visible");
    },
});

[0, 1].forEach((day) =>
    registerProp(`sheet-${day}`, {
        layer: "front",
        box: [-38, -40, 38, 40],
        draw: () => `<rect class="mascot-paper" x="-38" y="-40" width="76" height="80" rx="8" stroke="var(--mascot-main)" stroke-width="0"/><path class="mascot-line-ink" stroke-width="9" d="${DIGITS[day]}"/>`,
    }),
);

const TEARS = [1650, 2850];

export const usingCalendar = defineClip({
    id: "using.calendar",
    still: 4700,
    state: "using",
    weight: "common",
    topic: "calendar",
    duration: 6800,
    faces: [
        [60, "calm", 200],
        [900, "think", 200],
        ...TEARS.flatMap((at): [number, "effort" | "think", number][] => [
            [at - 420, "effort", 150],
            [at + 260, "think", 220],
        ]),
        [3700, "notice", 140],
        [4350, "proud", 200],
        [6250, "hi", 260],
    ],
    gaze: [
        [100, 15, -2, 200],
        ...TEARS.flatMap((at): [number, number, number, number][] => [
            [at + 100, 9, 15, 300],
            [at + 560, 15, 0, 200],
        ]),
        [6100, 0, 0, 220],
    ],
    blinks: [1150, 2350, 3500],
    autoBlink: false,
    move: {
        k: step(100, 1, 0.74, 5650),
        x: step(100, 0, -60, 5650),
        y: [...TEARS.flatMap((at) => hop(at - 330, 40, 0, 165)), ...hop(4400, 14, 0, 130)],
        sy: [
            ...TEARS.flatMap((at): Key[] => [
                [at - 560, 1],
                [at - 340, 0.8, "soft"],
                [at - 220, 1.12, "enter"],
                [at - 10, 1.06, "soft"],
                [at + 60, 0.76, "enter"],
                [at + 480, 1, "settle"],
            ]),
            [4220, 1],
            [4390, 0.9, "soft"],
            [4500, 1.07, "enter"],
            [4740, 0.93, "soft"],
            [5100, 1, "settle"],
        ],
        rot: [[3500, 0], [3900, 7, "soft"], [4500, 7], [5000, 0, "settle"]],
    },
    props: [
        {
            id: "calendar",
            kind: "calendar",
            move: {
                ...swell(220, 5700, 1.14),
                x: [[220, 101]],
                y: [[220, FLOOR], ...TEARS.flatMap((at): Key[] => [[at + 10, FLOOR], [at + 110, FLOOR - 15, "rise"], [at + 220, FLOOR, "fall"]])],
                rot: TEARS.flatMap((at): Key[] => [[at + 10, 0], [at + 110, 4, "soft"], [at + 220, -2, "soft"], [at + 400, 0, "soft"]]),
                level: [[TEARS[0]! + 60, 0], [TEARS[0]! + 61, 1, "hold"], [TEARS[1]! + 60, 1], [TEARS[1]! + 61, 2, "hold"], [3720, 2], [4260, 3, "move"]],
            },
        },
        ...TEARS.map((at, index): PropUse => ({
            id: `sheet-${index}`,
            kind: `sheet-${index}`,
            move: {
                x: [[at + 60, 104], [at + 330, 84, "soft"], [at + 620, 108, "sway"], [at + 860, 92, "sway"]],
                y: [[at + 60, 24], [at + 200, -18, "rise"], [at + 860, 104, "fall"]],
                rot: [[at + 60, 0], [at + 330, -22, "soft"], [at + 620, 16, "sway"], [at + 860, -14, "sway"]],
                k: [[at + 60, 1.16], [at + 860, 0.7, "soft"]],
                show: [[at + 59, 0], [at + 60, 1, "hold"], [at + 700, 1], [at + 860, 0, "soft"]],
            },
        })),
    ],
});

registerProp("bar", {
    layer: "back",
    box: (level) => [-31, -Math.max(6, level), 31, 0],
    draw: () => `<rect data-part="bar" class="mascot-sky" x="-31" width="62" rx="10"/>`,
    level: (node, value) => {
        const height = Math.max(6, value);
        part(node, "bar")?.setAttribute("y", (-height).toFixed(1));
        part(node, "bar")?.setAttribute("height", height.toFixed(1));
        part(node, "bar")?.setAttribute("class", height > 108 ? "mascot-good" : "mascot-sky");
    },
});

const LIFTS = [
    { at: 900, x: -92, height: 40 },
    { at: 2100, x: 0, height: 80 },
    { at: 3300, x: 90, height: 124 },
] as const;
const SINK = 5100;

export const usingBars = defineClip({
    id: "using.bars",
    still: 4500,
    state: "using",
    weight: "common",
    topic: "numbers",
    duration: 6500,
    faces: [
        [60, "calm", 200],
        ...LIFTS.flatMap(({ at }, index): [number, "notice" | "bright" | "cheer", number][] => [
            [at + 20, "notice", 120],
            [at + 480, index === 2 ? "cheer" : "bright", 200],
        ]),
        [4900, "notice", 140],
        [5700, "sheepish", 200],
        [6080, "hi", 260],
    ],
    gaze: [
        [120, -14, 6, 180],
        [900, 0, 15, 160],
        [1600, 15, 9, 180],
        [2130, 0, 15, 160],
        [2800, 15, 7, 180],
        [3330, 0, 14, 160],
        [3850, 0, -6, 200],
        [4920, 0, 15, 160],
        [5800, 0, 0, 220],
    ],
    blinks: [1500, 2700, 4400],
    autoBlink: false,
    move: {
        k: [[100, 1], [560, 0.62, "soft"], [5450, 0.62], [5950, 1, "soft"]],
        x: [
            [100, 0],
            [560, -92, "soft"],
            [1760, -92],
            [2080, 0, "sway"],
            [2960, 0],
            [3280, 90, "sway"],
            [5400, 90],
            [5900, 0, "soft"],
        ],
        y: [
            [900, 0],
            [1200, -48, "enter"],
            [1420, -40, "soft"],
            [1760, -40],
            [1930, -72, "rise"],
            [2090, -8, "fall"],
            [2400, -90, "enter"],
            [2620, -80, "soft"],
            [2960, -80],
            [3130, -108, "rise"],
            [3290, -8, "fall"],
            [3640, -134, "enter"],
            [3860, -124, "soft"],
            [SINK, -124],
            [SINK + 330, 0, "exit"],
        ],
        rot: [[1760, 0], [1920, 8, "soft"], [2120, 0, "soft"], [2960, 0], [3120, 8, "soft"], [3320, 0, "soft"], [3900, -7, "sway"], [4300, 7, "sway"], [4700, -5, "sway"], [5000, 0, "sway"]],
        sy: [
            ...LIFTS.flatMap(({ at }): Key[] => [
                [at, 1],
                [at + 110, 0.76, "enter"],
                [at + 320, 1.12, "soft"],
                [at + 640, 1, "settle"],
                [at + 690, 1],
            ]),
            [SINK, 1],
            [SINK + 180, 1.14, "soft"],
            [SINK + 330, 1.08, "soft"],
            [SINK + 400, 0.72, "enter"],
            [SINK + 850, 1, "settle"],
        ],
    },
    props: LIFTS.map(({ at, x, height }, index): PropUse => ({
        id: `bar-${index}`,
        kind: "bar",
        move: {
            x: [[at, x]],
            y: [[at, 84]],
            level: [
                [at, 0],
                [at + 300, height + 8, "enter"],
                [at + 520, height, "soft"],
                [SINK - (2 - index) * 60, height],
                [SINK + 330 - (2 - index) * 60, 0, "exit"],
            ],
            show: [[at - 1, 0], [at, 1, "hold"], [SINK + 320 - (2 - index) * 60, 1], [SINK + 335 - (2 - index) * 60, 0, "hold"]],
        },
    })),
});

const bookPath = (x: number, height: number, tone: string, band: string) =>
    `<rect class="mascot-${tone}" x="${x}" y="${-height - 12}" width="34" height="${height}" rx="6"/><rect class="mascot-${band}" x="${x + 8}" y="${-height + 2}" width="18" height="11" rx="4"/>`;

registerProp("shelf", {
    layer: "front",
    box: [-104, -96, 104, 0],
    draw: () =>
        `${bookPath(-90, 78, "sky", "paper")}${bookPath(-54, 84, "good", "paper")}${bookPath(20, 84, "warm", "paper")}${bookPath(56, 74, "sky", "paper")}<rect class="mascot-tan" x="-104" y="-14" width="208" height="14" rx="7"/>`,
});

registerProp("tome", {
    layer: "back",
    box: [-17, -84, 17, 0],
    draw: () => `<rect class="mascot-tan" x="-17" y="-84" width="34" height="84" rx="6"/><rect class="mascot-paper" x="-9" y="-70" width="18" height="11" rx="4"/>`,
});

const SHELF_FLOOR = 152;
const STOMPS = [
    { at: 2350, from: 48, to: 22 },
    { at: 3600, from: 22, to: 0 },
] as const;
const PERCH = -28;

export const usingShelf = defineClip({
    id: "using.shelf",
    still: 1700,
    state: "using",
    weight: "common",
    topic: "knowledge",
    duration: 6900,
    faces: [
        [60, "notice", 180],
        [900, "sheepish", 200],
        [1950, "serious", 200],
        ...STOMPS.flatMap(({ at }): [number, "effort" | "serious", number][] => [
            [at - 60, "effort", 120],
            [at + 400, "serious", 200],
        ]),
        [4250, "proud", 200],
        [6350, "hi", 260],
    ],
    gaze: [
        [60, 0, 15, 160],
        [1000, -12, 13, 200],
        [1500, 12, 13, 240],
        [2000, 0, 15, 200],
        [4250, 0, 0, 220],
    ],
    blinks: [1950, 3100, 5500],
    autoBlink: false,
    move: {
        k: step(100, 1, 0.7, 5750),
        y: [
            [260, 0],
            [600, PERCH - 56, "enter"],
            [760, PERCH - 48, "soft"],
            ...STOMPS.flatMap(({ at, from, to }): Key[] => [
                [at, PERCH - from],
                [at + 210, PERCH - from - 40, "rise"],
                [at + 390, PERCH - from, "fall"],
                [at + 450, PERCH - to, "enter"],
            ]),
            [5750, PERCH],
            [5900, PERCH - 26, "rise"],
            [6120, 0, "fall"],
        ],
        rot: [
            [600, 0],
            [900, 9, "soft"],
            [1250, -10, "sway"],
            [1600, 8, "sway"],
            [1950, -4, "sway"],
            [2300, 0, "sway"],
            [3000, 5, "soft"],
            [3300, -4, "sway"],
            [3560, 0, "sway"],
            [4400, -5, "sway"],
            [4750, 5, "sway"],
            [5100, 0, "sway"],
        ],
        sy: [
            [300, 1],
            [440, 0.8, "enter"],
            [700, 1.05, "soft"],
            [1000, 1, "soft"],
            ...STOMPS.flatMap(({ at }): Key[] => [
                [at - 240, 1],
                [at - 10, 0.8, "soft"],
                [at + 130, 1.13, "enter"],
                [at + 380, 1.06, "soft"],
                [at + 470, 0.68, "enter"],
                [at + 900, 1, "settle"],
            ]),
            [5550, 1],
            [5750, 0.88, "soft"],
            [5880, 1.08, "enter"],
            [6100, 1.02, "soft"],
            [6180, 0.84, "enter"],
            [6600, 1, "settle"],
        ],
    },
    props: [
        {
            id: "tome",
            kind: "tome",
            move: {
                x: [[240, 1]],
                y: [
                    [240, SHELF_FLOOR],
                    [600, SHELF_FLOOR - 68, "enter"],
                    [760, SHELF_FLOOR - 60, "soft"],
                    ...STOMPS.flatMap(({ at, from, to }): Key[] => [[at + 390, SHELF_FLOOR - 12 - from], [at + 450, SHELF_FLOOR - 12 - to, "enter"]]),
                    [5880, SHELF_FLOOR - 12],
                    [6160, SHELF_FLOOR, "exit"],
                ],
                k: [[240, 0], [560, 1, "enter"], [5880, 1], [6160, 0, "exit"]],
                rot: [[600, 0], [900, 4, "soft"], [1250, -4, "sway"], [1600, 3, "sway"], [2300, 0, "sway"]],
            },
        },
        {
            id: "shelf",
            kind: "shelf",
            move: {
                y: [[240, SHELF_FLOOR]],
                k: [[240, 0], [560, 1, "enter"], [5880, 1], [6160, 0, "exit"]],
                stretch: STOMPS.flatMap(({ at }): Key[] => [[at + 400, 1], [at + 480, 0.94, "enter"], [at + 800, 1, "settle"]]),
            },
        },
    ],
});

export default [usingWrench, usingSwitches, usingBlocks, usingPlug, usingCalendar, usingBars, usingShelf];
