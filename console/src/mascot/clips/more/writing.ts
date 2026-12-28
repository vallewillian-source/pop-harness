import "../props";
import { defineClip, type Key } from "../../clip";
import { registerProp } from "../../props";
import { bake, scribblePoint } from "../shapes";
import { part, shown, step, swell, wave } from "../kit";

registerProp("mug", {
    layer: "front",
    box: [-34, -30, 52, 34],
    draw: () =>
        `<path class="mascot-line-paper" stroke-width="10" d="M28 -14H34Q45 -14 45 -2Q45 10 32 10H28"/><path class="mascot-paper" d="M-32 -28H32V16Q32 34 14 34H-14Q-32 34 -32 16Z"/><path class="mascot-sky" d="M-32 -4H32V10H-32Z"/>`,
});
registerProp("wisp", {
    layer: "front",
    leave: "fade",
    box: [-10, -30, 10, 4],
    draw: () => `<path class="mascot-line-main" stroke-width="7" d="M0 0Q-9 -8 0 -15Q9 -22 0 -30"/>`,
});

const SIPS = [1700, 4300] as const;

export const patienceCoffee = defineClip({
    id: "patience.coffee",
    still: 1000,
    state: "patience",
    weight: "uncommon",
    duration: 8000,
    faces: [
        [100, "calm", 220],
        [900, "bright", 200],
        [SIPS[0] - 200, "effort", 180],
        [SIPS[0] + 900, "serene", 200],
        [3300, "calm", 220],
        [SIPS[1] - 200, "effort", 180],
        [SIPS[1] + 1100, "cheer", 200],
        [7450, "hi", 260],
    ],
    gaze: [[100, 0, 14, 200], [SIPS[0] - 200, 0, 0, 180], [3300, 14, -4, 260], [SIPS[1] - 300, 0, 6, 200], [6900, 0, 0, 220]],
    blinks: [3280],
    autoBlink: false,
    move: {
        rot: SIPS.flatMap((at): Key[] => [[at - 200, 0], [at + 150, -11, "soft"], [at + 750, -12], [at + 1100, 0, "settle"]]),
        sy: SIPS.flatMap((at): Key[] => [[at - 200, 1], [at + 150, 1.05, "soft"], [at + 750, 1.05], [at + 1000, 0.92, "soft"], [at + 1600, 1, "settle"]]),
        k: step(100, 1, 0.94, 6800),
    },
    props: [
        {
            id: "mug",
            kind: "mug",
            move: {
                ...swell(300, 7000),
                x: [[300, 34], ...SIPS.flatMap((at): Key[] => [[at - 200, 34], [at + 100, 4, "soft"], [at + 800, 4], [at + 1100, 34, "soft"]])],
                y: [[300, 72], ...SIPS.flatMap((at): Key[] => [[at - 200, 72], [at + 150, 38, "soft"], [at + 750, 36], [at + 1100, 72, "soft"]])],
                rot: SIPS.flatMap((at): Key[] => [[at - 200, 0], [at + 150, -14, "soft"], [at + 700, -26, "soft"], [at + 1100, 0, "soft"]]),
            },
        },
        ...[900, 3000, 3700, 5700, 6250].map((at, index) => ({
            id: `wisp-${index}`,
            kind: "wisp",
            move: {
                x: [[0, index % 2 ? 44 : 26]] as Key[],
                y: [[at, 40], [at + 1100, 24, "rise"]] as Key[],
                k: [[at, 0.5], [at + 700, 0.8, "soft"]] as Key[],
                show: [[at, 0], [at + 260, 0.9], [at + 700, 0.9], [at + 1100, 0]] as Key[],
            },
        })),
    ],
});

const STRIPES = 6;
const KNIT_LOOP = 5400;
registerProp("scarf", {
    layer: "front",
    box: (level) => [-94, -18, 94, level > STRIPES ? 60 : 20],
    draw: () =>
        `${Array.from({ length: STRIPES }, (_, index) => {
            const from = -90 + index * 30;
            const sag = (x: number) => 18 * (1 - (x / 90) ** 2);
            const [a, b, c] = [sag(from), sag(from + 15), sag(from + 30)];
            const mid = (2 * b - (a + c) / 2).toFixed(1);
            return `<path data-part="row-${index}" class="${index % 2 ? "mascot-paper" : "mascot-warm"}" visibility="hidden" d="M${from} ${(a - 13).toFixed(1)}Q${from + 15} ${(Number(mid) - 13).toFixed(1)} ${from + 30} ${(c - 13).toFixed(1)}V${(c + 11).toFixed(1)}Q${from + 15} ${(Number(mid) + 11).toFixed(1)} ${from} ${(a + 11).toFixed(1)}Z"/>`;
        }).join("")}<g data-part="tail" visibility="hidden"><rect class="mascot-warm" x="-66" y="10" width="30" height="46" rx="5"/><rect class="mascot-paper" x="-66" y="28" width="30" height="13"/></g>`,
    level: (node, value) => {
        for (let index = 0; index < STRIPES; index += 1) part(node, `row-${index}`)?.setAttribute("visibility", value > index + 0.5 ? "visible" : "hidden");
        part(node, "tail")?.setAttribute("visibility", value > STRIPES + 0.5 ? "visible" : "hidden");
    },
});
registerProp("needles", {
    layer: "front",
    box: [-34, -40, 34, 26],
    draw: () => `<path class="mascot-line-shade" stroke-width="8" d="M-26 -32L16 20"/><path class="mascot-line-main" stroke-width="8" d="M26 -32L-16 20"/><circle class="mascot-sky" cx="-26" cy="-32" r="8"/><circle class="mascot-sky" cx="26" cy="-32" r="8"/>`,
});

const STITCH = 780;
const STITCHES = Array.from({ length: STRIPES }, (_, index) => 700 + index * STITCH);
const NECK = 26;

export const patienceKnit = defineClip({
    id: "patience.knit",
    still: 6800,
    state: "patience",
    weight: "uncommon",
    duration: 9200,
    faces: [
        [100, "calm", 220],
        [KNIT_LOOP - 300, "notice", 120],
        [KNIT_LOOP + 200, "proud", 200],
        [KNIT_LOOP + 1500, "serene", 220],
        [8700, "hi", 260],
    ],
    gaze: [[100, 0, 15, 200], ...STITCHES.map((at, index): [number, number, number, number] => [at, -14 + index * 6, 14, 300]), [KNIT_LOOP - 250, 0, 13, 120], [KNIT_LOOP + 200, 0, 0, 200]],
    blinks: [2150, 3900],
    autoBlink: false,
    move: {
        k: step(100, 1, 0.92, 8000),
        rot: [[600, 0], ...STITCHES.flatMap((at, index): Key[] => [[at + 200, index % 2 ? 2.4 : -2.4, "sway"]]), [KNIT_LOOP, 0, "sway"], ...wave(KNIT_LOOP + 500, 4, 190, 6, 0, 0.5).slice(1)],
        sy: [...STITCHES.flatMap((at): Key[] => [[at, 1], [at + 180, 0.97, "soft"], [at + 420, 1, "soft"]]), [KNIT_LOOP - 60, 1], [KNIT_LOOP + 140, 0.88, "soft"], [KNIT_LOOP + 700, 1, "settle"], [6900, 1], [7300, 1.04, "soft"], [7800, 1, "soft"]],
    },
    props: [
        {
            id: "scarf",
            kind: "scarf",
            move: {
                x: [[0, 0]],
                y: [[600, 70], [KNIT_LOOP - 260, 70], [KNIT_LOOP - 60, 82, "soft"], [KNIT_LOOP + 180, NECK + 16, "enter"], [KNIT_LOOP + 500, NECK + 20, "settle"], [8000, NECK + 20], [8300, NECK + 50, "exit"]],
                level: STITCHES.flatMap((at, index): Key[] => [[at, index], [at + 1, index + 1, "hold"]]).concat([[KNIT_LOOP + 150, STRIPES], [KNIT_LOOP + 151, STRIPES + 1, "hold"]]),
                k: [[600, 0.92], [KNIT_LOOP - 60, 0.92], [KNIT_LOOP + 180, 1.02, "enter"], [8000, 1.02], [8300, 0.3, "exit"]],
                show: shown(690, 8300),
            },
        },
        {
            id: "needles",
            kind: "needles",
            move: {
                x: [[300, -78], ...STITCHES.map((at, index): Key => [at + 60, -66 + index * 26, "soft"])],
                y: [[300, 62], ...STITCHES.flatMap((at, index): Key[] => [[at - 160, 62 + index], [at, 70 + index, "soft"], [at + 200, 60 + index, "soft"]])],
                rot: [[300, 0], ...STITCHES.flatMap((at): Key[] => [[at - 160, 12, "sway"], [at + 60, -14, "enter"], [at + 300, 0, "soft"]])],
                k: [[300, 0], [560, 0.9, "enter"], [KNIT_LOOP - 420, 0.9], [KNIT_LOOP - 220, 0, "exit"]],
            },
        },
    ],
});

registerProp("web", {
    layer: "front",
    leave: "fade",
    box: (level) => [-2, 0, 2, level],
    draw: () => `<path data-part="line" class="mascot-line-main" stroke-width="4.5" d="M0 0V.1"/>`,
    level: (node, value) => part(node, "line")?.setAttribute("d", `M0 0V${Math.max(0.1, value).toFixed(1)}`),
});
registerProp("spider", {
    layer: "front",
    box: [-30, -20, 30, 22],
    draw: () =>
        `<path class="mascot-line-shade" stroke-width="5.5" d="M-10 -4L-22 -14L-27 -6M-11 4L-25 4L-28 13M10 -4L22 -14L27 -6M11 4L25 4L28 13"/><circle class="mascot-shade" r="17"/><circle fill="#fff" cx="-6.5" cy="0" r="6"/><circle fill="#fff" cx="6.5" cy="0" r="6"/><g data-part="pupils"><circle fill="#16120a" cx="-6.5" cy="1" r="3"/><circle fill="#16120a" cx="6.5" cy="1" r="3"/></g>`,
    level: (node, value) => part(node, "pupils")?.setAttribute("transform", `translate(${(value * 2.4).toFixed(2)} ${(1.4 - Math.abs(value)).toFixed(2)})`),
});

const SPIDER_TOP = -176;
const SPIDER_K = 0.84;
const dangle: readonly Key[] = [[500, 0], [1500, 62, "soft"], [1700, 56, "soft"], [2500, 56], [3000, 74, "soft"], [5200, 74], [5320, 78, "soft"], [6000, 0, "exit"]];

export const patienceSpider = defineClip({
    id: "patience.spider",
    still: 3300,
    state: "patience",
    weight: "rare",
    duration: 7600,
    faces: [
        [900, "calm", 200],
        [1600, "notice", 110],
        [2900, { open: 1, arcL: 0, arcR: 0, size: 1.2, sizeL: 1, sizeR: 1, mw: 12, m1: 2, m2: 2, mx: 0, my: 22 }, 200],
        [3900, "hope", 220],
        [4800, "cheer", 180],
        [6000, "calm", 240],
        [7100, "hi", 260],
    ],
    gaze: [[900, -14, 6, 220], [1600, 0, -18, 110], [5700, 0, -20, 300], [6500, 0, 0, 240]],
    blinks: [3500, 3860, 6480],
    autoBlink: false,
    move: {
        k: step(900, 1, SPIDER_K, 6300),
        y: step(900, 0, 10, 6300),
        sy: [[1580, 1], [1680, 1.08, "enter"], [2300, 0.95, "soft"], [3000, 0.95], [3400, 1, "soft"], [4780, 1], [4900, 0.93, "soft"], [5010, 1.04, "soft"], [5120, 0.95, "soft"], [5500, 1, "settle"]],
        rot: [[3900, 0], [4250, 8, "soft"], [4650, 8], [4900, 0, "soft"]],
    },
    props: [
        { id: "web", kind: "web", move: { x: [[0, 0]], y: [[0, SPIDER_TOP]], level: dangle, show: shown(500, 6000) } },
        {
            id: "spider",
            kind: "spider",
            move: {
                x: [[0, 0]],
                y: dangle.map(([time, value, ease]): Key => [time, SPIDER_TOP + Math.max(20, value + 6), ease]),
                rot: [[1500, 0], [2000, 6, "sway"], [2500, -4, "sway"], [3000, 0, "sway"], [4000, 0], [4350, -12, "soft"], [4700, -12], [5000, 0, "settle"]],
                k: [[500, 0.3], [700, 0.95, "enter"], [5800, 0.95], [6000, 0.2, "exit"]],
                level: [[1700, 0], [1950, -1, "enter"], [2400, -1], [2650, 1, "enter"], [2950, 0, "enter"]],
                show: shown(500, 6000),
            },
        },
    ],
});

const PRESSES = [1100, 1950, 2800] as const;
const SPOTS = [-66, 0, 66] as const;
registerProp("sheet", {
    layer: "back",
    box: [-104, 0, 104, 30],
    draw: () => `<path class="mascot-paper" d="M-92 0H92L104 26Q105 30 100 30H-100Q-105 30 -104 26Z"/>`,
});
registerProp("mark", {
    layer: "front",
    leave: "fade",
    box: [-26, -7, 26, 7],
    draw: () => `<path class="mascot-line-ink" stroke-width="12" d="M-20 0H20"/>`,
});

export const writingStamps = defineClip({
    id: "writing.stamps",
    still: 3400,
    state: "writing",
    weight: "uncommon",
    duration: 6300,
    faces: [
        [80, "calm", 200],
        ...PRESSES.flatMap((at): [number, "effort" | "bright", number][] => [[at - 120, "effort", 90], [at + 160, "bright", 160]]),
        [3700, "proud", 200],
        [5850, "hi", 260],
    ],
    gaze: [[80, 0, 14, 200], [3700, 0, 14, 200], [4700, 0, 0, 220]],
    blinks: [4680],
    autoBlink: false,
    move: {
        k: [[80, 1], [540, 0.78, "soft"], [5000, 0.78], [5480, 1, "soft"]],
        x: [[80, 0], [560, SPOTS[0], "soft"], [PRESSES[0] + 260, SPOTS[0]], [PRESSES[1] - 220, SPOTS[1], "sway"], [PRESSES[1] + 260, SPOTS[1]], [PRESSES[2] - 220, SPOTS[2] - 8, "sway"], [PRESSES[2] + 260, SPOTS[2] - 8], [3650, 0, "sway"]],
        y: [[560, 0], ...PRESSES.flatMap((at): Key[] => [[at - 330, -6], [at - 130, -74, "rise"], [at, -8, "fall"], [at + 180, -8]]), [3350, -58, "rise"], [3600, -44, "soft"], [5000, -44], [5480, 0, "soft"]],
        sy: PRESSES.flatMap((at): Key[] => [[at - 330, 1], [at - 120, 1.1, "enter"], [at - 10, 1.12], [at + 60, 0.74, "enter"], [at + 380, 1, "settle"]]),
    },
    props: [
        { id: "sheet", kind: "sheet", move: { ...swell(260, 5000), x: [[260, 0]], y: [[260, 58]] } },
        ...PRESSES.map((at, index) => ({
            id: `mark-${index}`,
            kind: "mark",
            move: {
                x: [[0, SPOTS[index]! * 0.98]] as Key[],
                y: [[at, 73], [5000, 73], [5280, 62, "exit"]] as Key[],
                k: [[at, 1.1], [at + 200, 1, "soft"], [5000, 1], [5250, 0, "exit"]] as Key[],
                show: shown(at + 20, 5250),
            },
        })),
    ],
});

registerProp("eraser", {
    layer: "front",
    box: [-26, -40, 26, 4],
    draw: () => `<g transform="rotate(-24)"><path class="mascot-warm" d="M-18 -16H18V-6Q18 2 10 2H-10Q-18 2 -18 -6Z"/><path class="mascot-sky" d="M-18 -16H18V-32Q18 -40 10 -40H-10Q-18 -40 -18 -32Z"/></g>`,
});
registerProp("line", {
    layer: "front",
    leave: "fade",
    box: (level) => [-6, -6, level + 6, 6],
    draw: () => `<path data-part="line" class="mascot-line-main" stroke-width="12" d="M0 0h.1"/>`,
    level: (node, value) => part(node, "line")?.setAttribute("d", `M0 0h${Math.max(0.1, value).toFixed(1)}`),
});
registerProp("squiggle", {
    layer: "front",
    leave: "fade",
    box: [-8, -20, 84, 16],
    draw: () => `<path class="mascot-line-warm" stroke-width="10" d="M0 0Q9 -20 18 0T36 0T48 -12T54 8T66 -10T78 2"/>`,
});

const SLIP = 1500;
const RUB = 2800;
const REDO = 4100;
const LINE_Y = 78;

export const writingFix = defineClip({
    id: "writing.fix",
    still: 2200,
    state: "writing",
    weight: "uncommon",
    duration: 7000,
    faces: [
        [80, "calm", 200],
        [SLIP + 100, "notice", 100],
        [SLIP + 650, "doubt", 200],
        [RUB - 100, "effort", 160],
        [REDO - 100, "calm", 200],
        [5000, "proud", 200],
        [6500, "hi", 260],
    ],
    gaze: [[80, -14, 14, 200], [SLIP - 200, 10, 14, 500], [SLIP + 650, 13, 12, 200], [REDO - 200, 2, 14, 200], [REDO + 700, 15, 14, 500], [5100, 0, 10, 200], [5800, 0, 0, 220]],
    blinks: [REDO - 250],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.86, 5700),
        y: step(80, 0, -46, 5700),
        sy: [[SLIP + 80, 1], [SLIP + 190, 1.09, "enter"], [SLIP + 700, 1, "settle"], [5000, 1], [5160, 0.93, "soft"], [5500, 1, "settle"]],
        rot: [[SLIP + 500, 0], [SLIP + 800, 6, "soft"], [RUB - 200, 6], ...Array.from({ length: 8 }, (_, index): Key => [RUB + index * 130, index % 2 ? -4 : 4, "sway"]), [REDO, 0, "settle"]],
        x: [[RUB - 200, 0], ...Array.from({ length: 8 }, (_, index): Key => [RUB + index * 130, index % 2 ? -5 : 7, "sway"]), [REDO, 0, "settle"]],
    },
    props: [
        { id: "first", kind: "line", move: { x: [[0, -84]], y: [[0, LINE_Y]], level: [[620, 0], [1050, 66, "sway"]], show: [[619, 0], [620, 1, "hold"], [5700, 1], [5980, 0]] } },
        { id: "slip", kind: "squiggle", move: { x: [[0, 2]], y: [[0, LINE_Y - 2]], k: [[SLIP - 250, 0], [SLIP + 60, 1, "enter"], [RUB, 1], [RUB + 950, 0.7, "soft"]], show: [[SLIP - 250, 1], [RUB, 1], [RUB + 950, 0]] } },
        {
            id: "eraser",
            kind: "eraser",
            move: {
                x: [[RUB - 450, 96], [RUB - 60, 16, "soft"], ...Array.from({ length: 8 }, (_, index): Key => [RUB + index * 130, 14 + index * 7 + (index % 2 ? 26 : 0), "sway"]), [REDO - 60, 104, "soft"]],
                y: [[RUB - 450, 40], [RUB - 60, LINE_Y + 4, "soft"], [RUB + 920, LINE_Y + 4], [REDO - 60, 44, "soft"]],
                rot: [[RUB - 450, 20], [RUB, 0, "soft"], ...wave(RUB + 1, 6, 130, 7).slice(1)],
                k: [[RUB - 450, 0], [RUB - 200, 1, "enter"], [REDO - 260, 1], [REDO - 60, 0, "exit"]],
            },
        },
        { id: "second", kind: "line", move: { x: [[0, 4]], y: [[0, LINE_Y]], level: [[REDO, 0], [REDO + 600, 82, "sway"]], show: [[REDO - 1, 0], [REDO, 1, "hold"], [5700, 1], [5980, 0]] } },
    ],
});

registerProp("inkwell", {
    layer: "front",
    box: [-28, -36, 28, 0],
    draw: () => `<rect class="mascot-shade" x="-15" y="-38" width="30" height="14" rx="4"/><path class="mascot-sky" d="M-16 -26H16L27 -10Q30 0 20 0H-20Q-30 0 -27 -10Z"/>`,
});
registerProp("quill", {
    layer: "front",
    box: [-10, -112, 38, 2],
    draw: () =>
        `<path class="mascot-paper" d="M4 -28C-8 -58 0 -94 36 -112C42 -78 34 -46 10 -24Z"/><path class="mascot-line-shade" stroke-width="5" d="M0 0L8 -28L25 -82"/>`,
});
const FLOURISH = { from: 1900, to: 4300 } as const;
const PAGE = { x: -78, y: 70, k: 0.92 } as const;
const progress = (time: number) => {
    const u = (time - FLOURISH.from) / (FLOURISH.to - FLOURISH.from);
    return u < 0.5 ? 2 * u * u : 1 - 2 * (1 - u) * (1 - u);
};

export const writingQuill = defineClip({
    id: "writing.quill",
    still: 3700,
    state: "writing",
    weight: "uncommon",
    duration: 7300,
    faces: [
        [80, "calm", 200],
        [FLOURISH.from, "show", 200],
        [FLOURISH.to + 250, "blow", 180],
        [5500, "proud", 220],
        [6800, "hi", 260],
    ],
    gaze: [[80, 18, 10, 200], [1500, -13, 13, 300], [2200, -10, 14, 200], [FLOURISH.to - 300, 13, 14, 1700], [FLOURISH.to + 250, 0, 12, 200], [5500, 0, 0, 200]],
    blinks: [1480],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.84, 5900),
        y: step(80, 0, -46, 5900),
        rot: [[600, 0], [1000, 6, "soft"], [1500, 0, "soft"], [FLOURISH.from, -5, "soft"], ...bake(FLOURISH.from + 60, FLOURISH.to, 60, (time) => -5 + 10 * progress(time)), [FLOURISH.to + 300, 0, "soft"]],
        sy: [[FLOURISH.to + 200, 1], [FLOURISH.to + 420, 1.09, "soft"], [5300, 0.9, "sway"], [5800, 1, "settle"]],
        x: [[FLOURISH.to + 420, 0], ...wave(FLOURISH.to + 440, 3, 190, 5).slice(1)],
    },
    props: [
        { id: "well", kind: "inkwell", move: { ...swell(240, 5950), x: [[240, 104]], y: [[240, 90]] } },
        { id: "ink", kind: "scribble", move: { x: [[0, PAGE.x]], y: [[0, PAGE.y]], k: [[0, PAGE.k]], level: [[FLOURISH.from, 0], ...bake(FLOURISH.from + 60, FLOURISH.to, 60, progress)], show: [[FLOURISH.from - 1, 0], [FLOURISH.from, 1, "hold"], [5900, 1], [6200, 0]] } },
        {
            id: "quill",
            kind: "quill",
            move: {
                x: [[420, 118], [800, 102, "soft"], [1400, 102], [FLOURISH.from, PAGE.x, "soft"], ...bake(FLOURISH.from + 60, FLOURISH.to, 60, (time) => PAGE.x + scribblePoint(progress(time)).x * PAGE.k), [FLOURISH.to + 500, 100, "soft"], [5900, 100]],
                y: [[420, 20], [800, 34, "soft"], [1000, 70, "soft"], [1180, 60, "soft"], [1340, 70, "soft"], [1520, 30, "rise"], [FLOURISH.from, PAGE.y, "soft"], ...bake(FLOURISH.from + 60, FLOURISH.to, 60, (time) => PAGE.y + scribblePoint(progress(time)).y * PAGE.k), [FLOURISH.to + 260, 34, "rise"], [FLOURISH.to + 500, 68, "fall"], [5900, 68]],
                rot: [[420, -10], [1520, 6, "soft"], [FLOURISH.from, 2, "soft"], ...bake(FLOURISH.from + 60, FLOURISH.to, 60, (time) => 4 + 7 * Math.sin(progress(time) * 31)), [FLOURISH.to + 500, -16, "soft"]],
                k: [[420, 0], [700, 0.95, "enter"], [5950, 0.95], [6200, 0, "exit"]],
            },
        },
    ],
});

registerProp("crumple", {
    layer: "front",
    box: [-30, -28, 30, 28],
    draw: () => `<path class="mascot-paper" d="M-28 -6L-16 -26L4 -22L20 -27L29 -8L24 12L28 20L8 28L-10 22L-24 25L-30 8Z"/><path class="mascot-line-main" stroke-width="5" d="M-14 -12L0 -4L12 -14M0 -4L-6 12M8 6L18 2"/>`,
});
registerProp("draft", {
    layer: "front",
    box: [-46, -62, 46, 62],
    draw: () => `<rect class="mascot-paper" x="-46" y="-62" width="92" height="124" rx="9"/>${[-38, -16, 6, 28].map((y, index) => `<path data-part="row-${index}" class="mascot-line-main" stroke-width="10" d="M-28 ${y}H${index % 2 ? 10 : 28}"/>`).join("")}`,
    level: (node, value) => {
        for (let index = 0; index < 4; index += 1) part(node, `row-${index}`)?.setAttribute("visibility", value > index + 0.5 ? "visible" : "hidden");
    },
});

const SQUEEZE = 1900;
const FLING = 3000;
const rows = (at: number): Key[] => [0, 1, 2, 3].flatMap((index): Key[] => [[at + index * 170, index], [at + index * 170 + 1, index + 1, "hold"]]);

export const writingCrumple = defineClip({
    id: "writing.crumple",
    still: 5600,
    state: "writing",
    weight: "rare",
    duration: 7600,
    faces: [
        [80, "calm", 200],
        [1250, "doubt", 200],
        [SQUEEZE - 100, "effort", 120],
        [SQUEEZE + 700, "serious", 160],
        [FLING - 60, "grimace", 80],
        [FLING + 500, "notice", 120],
        [4050, "bright", 200],
        [5500, "cheer", 200],
        [7100, "hi", 260],
    ],
    gaze: [[80, 0, 13, 200], [1250, 0, 11, 200], [SQUEEZE + 700, 16, 4, 200], [FLING, 16, -14, 140], [FLING + 500, 21, -10, 200], [4100, 0, 13, 200], [5500, 0, 0, 200]],
    blinks: [1230, 4060],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.84, 6400),
        y: step(80, 0, -44, 6400),
        sy: [[SQUEEZE - 140, 1], [SQUEEZE + 80, 0.84, "enter"], [SQUEEZE + 260, 0.93, "soft"], [SQUEEZE + 420, 0.82, "enter"], [SQUEEZE + 800, 1, "settle"], [FLING - 260, 1], [FLING - 80, 0.88, "soft"], [FLING + 60, 1.1, "exit"], [FLING + 600, 1, "settle"], [5480, 1], [5600, 0.92, "enter"], [6000, 1, "settle"]],
        rot: [[FLING - 260, 0], [FLING - 80, -14, "soft"], [FLING + 70, 14, "exit"], [FLING + 700, 0, "settle"], ...wave(5600, 3, 160, 5, 0, 0.5)],
        x: [[FLING - 260, 0], [FLING - 80, -16, "soft"], [FLING + 70, 12, "exit"], [FLING + 700, 0, "settle"]],
    },
    props: [
        {
            id: "bad",
            kind: "draft",
            move: {
                x: [[240, 0]],
                y: [[240, 74]],
                k: [[240, 0], [520, 0.9, "enter"], [SQUEEZE, 0.9], [SQUEEZE + 200, 0.42, "enter"]],
                rot: [[SQUEEZE, 0], [SQUEEZE + 200, 30, "enter"]],
                stretch: [[SQUEEZE, 1], [SQUEEZE + 120, 0.7, "soft"], [SQUEEZE + 200, 0.8]],
                level: rows(560),
                show: shown(240, SQUEEZE + 150),
            },
        },
        {
            id: "ball",
            kind: "crumple",
            move: {
                x: [[SQUEEZE + 140, 0], [FLING - 260, 0], [FLING - 80, -14, "soft"], [FLING + 60, 40, "exit"], [FLING + 560, 142, "linear"]],
                y: [[SQUEEZE + 140, 66], [SQUEEZE + 520, 60, "soft"], [FLING - 260, 60], [FLING - 80, 66, "soft"], [FLING + 60, 20, "exit"], [FLING + 330, -106, "rise"], [FLING + 560, -84, "fall"]],
                rot: [[SQUEEZE + 140, 0], [SQUEEZE + 400, -50, "enter"], [FLING, -40, "soft"], [FLING + 560, 320, "linear"]],
                k: [[SQUEEZE + 140, 1.3], [SQUEEZE + 460, 0.95, "enter"], [FLING + 330, 0.9], [FLING + 560, 0.3, "exit"]],
                show: shown(SQUEEZE + 140, FLING + 560),
            },
        },
        {
            id: "good",
            kind: "draft",
            move: { ...swell(3900, 6450, 0.9), x: [[3900, 0]], y: [[3900, 74]], level: rows(4500) },
        },
    ],
});

export default [patienceCoffee, patienceKnit, patienceSpider, writingStamps, writingFix, writingQuill, writingCrumple];
