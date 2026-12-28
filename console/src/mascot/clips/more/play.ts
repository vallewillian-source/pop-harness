import "../props";
import { defineClip, type Key } from "../../clip";
import { registerProp } from "../../props";
import { bake } from "../shapes";
import { fall, part, shown, step, swell, wave } from "../kit";

const COOKIE = [
    "M-29 0A29 29 0 1 1 29 0A29 29 0 1 1 -29 0Z",
    "M-26 -13A29 29 0 1 1 -14 25C-4 20 -4 12 -10 8C-4 0 -8 -8 -14 -8C-18 -14 -22 -14 -26 -13Z",
    "M2 -29A29 29 0 0 1 24 16C18 16 16 8 10 6C12 -2 6 -8 0 -8C2 -16 -2 -22 2 -29Z",
];
const CHIPS = ["M-13 -10h.01M9 -13h.01M12 9h.01M-9 13h.01", "M9 -13h.01M12 9h.01M-2 -19h.01", "M12 -13h.01M17 2h.01"];

registerProp("cookie", {
    layer: "front",
    box: [-30, -30, 30, 30],
    draw: () =>
        COOKIE.map(
            (outline, index) =>
                `<g data-part="bite-${index}"${index === 0 ? "" : ' visibility="hidden"'}><path fill="#935f35" d="${outline}"/><path class="mascot-line-ink" stroke-width="9" d="${CHIPS[index]}"/></g>`,
        ).join(""),
    level: (node, value) =>
        COOKIE.forEach((_, index) => part(node, `bite-${index}`)?.setAttribute("visibility", Math.round(value) === index ? "visible" : "hidden")),
});

registerProp("crumb", { layer: "front", box: [-7, -7, 7, 7], draw: () => `<circle fill="#935f35" r="6.5"/>` });

const CHOMPS = [2050, 3300] as const;
const chew = (at: number, count: number): Key[] =>
    Array.from({ length: count }, (_, index): Key => [at + index * 130, index % 2 ? 0 : 5, "sway"]);

export const idleCookie = defineClip({
    id: "idle.cookie",
    state: "idle",
    weight: "rare",
    duration: 7600,
    faces: [
        [500, "notice", 120],
        [1150, "hope", 200],
        [CHOMPS[0] - 330, "yawn", 180],
        [CHOMPS[0], "munch", 70],
        [CHOMPS[1] - 330, "yawn", 180],
        [CHOMPS[1], "munch", 70],
        [4750, "cheer", 200],
        [5700, { open: 1, arcL: 0, arcR: 0, size: 1.1, sizeL: 1, sizeR: 1, mw: 9, m1: 6, m2: 14, mx: 8, my: 21 }, 160],
        [6450, "bright", 200],
        [7150, "hi", 260],
    ],
    gaze: [
        [420, 0, -17, 130],
        [900, 6, 10, 160],
        [1700, 0, -4, 160],
        [2500, 0, 4, 200],
        [CHOMPS[1] - 330, 0, -4, 160],
        [4700, 0, 0, 200],
        [5650, 14, 9, 200],
        [6450, 0, 0, 200],
    ],
    blinks: [1120, 4600, 6430],
    autoBlink: false,
    move: {
        m2: [[2230, 0], ...chew(2300, 7), [3240, 0, "soft"], ...chew(3500, 9), [4720, 0, "soft"]],
        sy: [
            [700, 1],
            [850, 0.95, "enter"],
            [1200, 1, "settle"],
            ...CHOMPS.flatMap((at): Key[] => [[at - 340, 1], [at - 90, 1.12, "soft"], [at + 40, 0.86, "exit"], [at + 420, 1, "settle"]]),
            [4600, 1],
            [4760, 1.07, "enter"],
            [5100, 1, "settle"],
        ],
        rot: [[CHOMPS[0] - 340, 0], [CHOMPS[0] - 90, -5, "soft"], [CHOMPS[0] + 40, 5, "exit"], [2500, 0, "settle"], [CHOMPS[1] - 340, 0], [CHOMPS[1] - 90, 5, "soft"], [CHOMPS[1] + 40, -4, "exit"], [3800, 0, "settle"], ...wave(4800, 3, 170, 5, 0, 0.6)],
    },
    props: [
        {
            id: "cookie",
            kind: "cookie",
            move: {
                x: [[420, 24], [1500, 30, "soft"], [CHOMPS[0] - 60, 6, "soft"], [CHOMPS[0] + 260, 38, "enter"], [CHOMPS[1] - 340, 38], [CHOMPS[1] - 30, 4, "soft"]],
                y: [...fall(420, -150, 62, 26, 320), [1300, 62], [1650, 40, "rise"], [CHOMPS[0] - 60, 32, "soft"], [CHOMPS[0] + 260, 52, "enter"], [CHOMPS[1] - 340, 52], [CHOMPS[1] - 30, 28, "soft"]],
                rot: [[420, -80], [900, 0, "soft"], [CHOMPS[0], 0], [CHOMPS[0] + 260, 14, "enter"]],
                k: [[420, 0.6], [560, 1, "enter"], [CHOMPS[1] - 60, 1], [CHOMPS[1] + 60, 0.3, "fall"]],
                level: [[CHOMPS[0] - 1, 0], [CHOMPS[0], 1, "hold"]],
                show: shown(420, CHOMPS[1] + 60),
            },
        },
        {
            id: "crumb",
            kind: "crumb",
            anchor: "face",
            follow: 0,
            move: { x: [[0, 34]], y: [[0, 33]], show: shown(CHOMPS[1] + 80, 6330), k: [[6200, 1], [6330, 0.2, "exit"]] },
        },
    ],
});

registerProp("carton", {
    layer: "front",
    box: [-100, -98, 100, 0],
    draw: () =>
        `<path class="mascot-tan" d="M-78 -98H78V-10Q78 0 68 0H-68Q-78 0 -78 -10Z"/><path fill="#8d683d" d="M-78 -98H-6L-14 -76H-94Q-101 -76 -97 -82ZM78 -98H6L14 -76H94Q101 -76 97 -82Z"/><path class="mascot-line-paper" stroke-width="8" d="M22 -46V-22M13 -36L22 -47L31 -36M52 -46V-22M43 -36L52 -47L61 -36"/>`,
});

const INTO = 1250;
const PEEKS = [2350, 3450] as const;
const LEAP = 4750;
const HIDDEN = 0;
const LOW = 0.52;

export const idleHide = defineClip({
    id: "idle.hide",
    state: "idle",
    weight: "rare",
    duration: 7100,
    faces: [
        [150, "doubt", 200],
        [800, "wink", 180],
        [INTO, "effort", 120],
        [PEEKS[0] - 200, "notice", 60],
        [LEAP, "cheer", 120],
        [6600, "hi", 260],
    ],
    gaze: [
        [150, -20, 0, 200],
        [500, 20, 0, 200],
        [900, 0, 0, 160],
        [PEEKS[0] - 200, -14, -6, 100],
        [PEEKS[0] + 300, 16, -6, 260],
        [PEEKS[1] - 100, -16, -6, 160],
        [PEEKS[1] + 350, 14, -6, 240],
        [LEAP, 0, 0, 100],
    ],
    blinks: [PEEKS[1] + 220],
    autoBlink: false,
    move: {
        k: [[INTO - 260, 1], [INTO + 260, LOW, "soft"], [LEAP, LOW], [LEAP + 260, 0.9, "enter"], [LEAP + 1150, 1, "soft"]],
        y: [
            [INTO - 260, 0],
            [INTO + 40, -96, "rise"],
            [INTO + 360, HIDDEN, "fall"],
            [PEEKS[0] - 60, HIDDEN],
            [PEEKS[0] + 180, -52, "enter"],
            [PEEKS[0] + 620, -52],
            [PEEKS[0] + 760, HIDDEN, "exit"],
            [PEEKS[1] - 60, HIDDEN],
            [PEEKS[1] + 180, -56, "enter"],
            [PEEKS[1] + 800, -56],
            [PEEKS[1] + 960, HIDDEN, "exit"],
            [LEAP, HIDDEN],
            [LEAP + 300, -80, "rise"],
            [LEAP + 620, 0, "fall"],
        ],
        x: [[INTO + 360, 0], [PEEKS[0] - 60, -20, "soft"], [PEEKS[0] + 760, -20], [PEEKS[1] - 60, 20, "soft"], [PEEKS[1] + 960, 20], [LEAP, 0, "soft"]],
        sy: [[INTO - 420, 1], [INTO - 240, 0.84, "soft"], [INTO - 60, 1.12, "enter"], [INTO + 340, 1.04, "soft"], [INTO + 430, 0.8, "enter"], [INTO + 800, 0.9, "settle"], [LEAP - 200, 0.9], [LEAP, 0.76, "soft"], [LEAP + 150, 1.2, "enter"], [LEAP + 480, 1.05, "soft"], [LEAP + 680, 0.8, "enter"], [LEAP + 1250, 1, "settle"]],
        rot: [[PEEKS[0] - 60, 0], [PEEKS[0] + 180, -8, "enter"], [PEEKS[0] + 760, 0, "soft"], [PEEKS[1] - 60, 0], [PEEKS[1] + 180, 9, "enter"], [PEEKS[1] + 960, 0, "soft"], ...wave(LEAP + 760, 5, 130, 6, 0, 0.7)],
    },
    props: [
        {
            id: "carton",
            kind: "carton",
            move: {
                x: [[INTO - 700, 0]],
                y: [[INTO - 700, 88]],
                rot: [[INTO + 350, 0], ...wave(INTO + 360, 3, 70, 2.4, 0, 0.8).slice(1), [LEAP - 420, 0], ...wave(LEAP - 400, 5, 65, 2.2).slice(1)],
                k: [[INTO - 700, 0], [INTO - 420, 1, "enter"], [LEAP + 330, 1], [LEAP + 560, 0, "exit"]],
                stretch: [[INTO - 540, 1.16], [INTO - 380, 0.9, "soft"], [INTO - 100, 1, "settle"], [LEAP, 1], [LEAP + 80, 0.86, "enter"], [LEAP + 330, 1.06, "soft"]],
            },
        },
    ],
});

registerProp("yoyo", {
    layer: "front",
    box: [-20, -20, 20, 20],
    draw: () => `<circle class="mascot-sky" r="20"/><circle class="mascot-paper" r="8"/><path class="mascot-line-paper" stroke-width="6" d="M-12 0H-14M12 0H14"/>`,
});

registerProp("string", {
    layer: "front",
    leave: "fade",
    box: (level) => [-3, -3, 3, level + 3],
    draw: () => `<path data-part="line" class="mascot-line-main" stroke-width="5" d="M0 0V.1"/>`,
    level: (node, value) => part(node, "line")?.setAttribute("d", `M0 0V${Math.max(0.1, value).toFixed(1)}`),
});

const HANG = { x: 74, y: 28 } as const;
const THROWS = [
    [1000, 84, 1],
    [2220, 90, 1],
    [3440, 94, 3],
] as const;
const drop = THROWS.flatMap(([at, reach, hold]): Key[] => [
    [at, 0],
    [at + 260, reach, "fall"],
    [at + 260 + hold * 160, reach - 2],
    [at + 640 + hold * 160, 0, "rise"],
]);
const YOYO_END = 5240;

export const idleYoyo = defineClip({
    id: "idle.yoyo",
    state: "idle",
    weight: "rare",
    duration: 6700,
    faces: [
        [150, "calm", 200],
        [1500, "bright", 200],
        [3640, "hope", 160],
        [4740, "proud", 200],
        [6200, "hi", 260],
    ],
    gaze: [[150, 18, 12, 200], [1650, 18, 4, 200], [2220, 18, 13, 160], [3000, 18, 4, 200], [3440, 18, 14, 160], [4440, 17, 2, 240], [4940, 0, 0, 220]],
    blinks: [1720, 4760],
    autoBlink: false,
    move: {
        y: [[150, 0], [620, -62, "soft"], [YOYO_END, -62], [YOYO_END + 460, 0, "soft"]],
        x: [[150, 0], [620, -24, "soft"], [YOYO_END, -24], [YOYO_END + 460, 0, "soft"]],
        k: [[150, 1], [620, 0.84, "soft"], [YOYO_END, 0.84], [YOYO_END + 460, 1, "soft"]],
        tail: THROWS.flatMap(([at, , hold]): Key[] => [[at - 220, 0], [at - 40, -18, "soft"], [at + 160, 14, "exit"], [at + 260 + hold * 160, 6, "soft"], [at + 420 + hold * 160, -16, "enter"], [at + 800 + hold * 160, 0, "settle"]]),
        rot: THROWS.flatMap(([at, , hold]): Key[] => [[at - 220, 0], [at - 40, -7, "soft"], [at + 200, 7, "exit"], [at + 300 + hold * 160, 5], [at + 460 + hold * 160, -4, "enter"], [at + 820 + hold * 160, 0, "settle"]]),
        sy: THROWS.flatMap(([at]): Key[] => [[at - 220, 1], [at - 40, 1.05, "soft"], [at + 200, 0.93, "exit"], [at + 640, 1, "settle"]]),
        ground: [[200, 0], [600, 1, "soft"], [YOYO_END, 1], [YOYO_END + 460, 0, "soft"]],
    },
    props: [
        {
            id: "string",
            kind: "string",
            move: { x: [[0, HANG.x - 24]], y: [[0, HANG.y - 9]], level: drop, show: shown(THROWS[0][0], YOYO_END - 260) },
        },
        {
            id: "yoyo",
            kind: "yoyo",
            move: {
                x: [[0, HANG.x - 24]],
                y: drop.map(([time, value, ease]): Key => [time, HANG.y + value, ease]),
                rot: [[THROWS[0][0], 0], [THROWS[2][0] + 700, 2600, "linear"], [YOYO_END - 700, 2900, "soft"]],
                k: [[620, 0], [900, 1, "spring"], [YOYO_END - 420, 1], [YOYO_END - 200, 0, "exit"]],
            },
        },
    ],
});

const HOOP_FROM = 900;
const HOOP_TURNS = 4;
const TURN = 720;
const HOOP_TO = HOOP_FROM + HOOP_TURNS * TURN;
const hoopAngle = (time: number) => ((time - HOOP_FROM) / TURN) * 2 * Math.PI;
const HOOP = "M-118 0A118 25 0 0 ";

registerProp("hoop-back", {
    layer: "back",
    box: [-122, -30, 122, 30],
    draw: () => `<path class="mascot-line-warm" stroke-width="13" d="${HOOP}1 118 0"/>`,
});
registerProp("hoop-front", {
    layer: "front",
    box: [-122, -30, 122, 30],
    draw: () => `<path class="mascot-line-warm" stroke-width="13" d="${HOOP}0 118 0"/>`,
});

const hoop = {
    x: [[300, 0], [HOOP_FROM, 0], ...bake(HOOP_FROM + 40, HOOP_TO, 40, (time) => 13 * Math.sin(hoopAngle(time))), [HOOP_TO + 300, 0, "soft"]],
    y: [[300, 58], [HOOP_FROM, 34, "soft"], [HOOP_TO, 34], [HOOP_TO + 420, 70, "fall"], [HOOP_TO + 520, 64, "rise"], [HOOP_TO + 620, 71, "fall"], [HOOP_TO + 1500, 71]],
    rot: [[HOOP_FROM, 0], ...bake(HOOP_FROM + 40, HOOP_TO, 40, (time) => 9 * Math.sin(hoopAngle(time) + 1.4)), ...wave(HOOP_TO + 80, 5, 70, 5, 0, 0.9).slice(1)],
    k: [[300, 0.3], [620, 0.94, "enter"], [HOOP_TO + 1300, 0.94], [HOOP_TO + 1550, 0.2, "exit"]],
    show: shown(300, HOOP_TO + 1550),
} satisfies Record<string, Key[]>;

export const idleHoop = defineClip({
    id: "idle.hoop",
    state: "idle",
    weight: "rare",
    duration: HOOP_TO + 2300,
    faces: [
        [150, "hope", 200],
        [HOOP_FROM, "bright", 200],
        [HOOP_FROM + TURN * 2, "cheer", 200],
        [HOOP_TO - 100, "notice", 120],
        [HOOP_TO + 750, "wink", 200],
        [HOOP_TO + 1800, "hi", 260],
    ],
    gaze: [[250, 0, 11, 180], [HOOP_FROM, 0, 0, 200], [HOOP_TO + 80, 0, 13, 160], [HOOP_TO + 750, 0, 0, 200]],
    blinks: [HOOP_TO + 1700],
    autoBlink: false,
    move: {
        k: step(250, 1, 0.88, HOOP_TO + 1500),
        x: [[HOOP_FROM, 0], ...bake(HOOP_FROM + 40, HOOP_TO, 40, (time) => -16 * Math.sin(hoopAngle(time)) * Math.min(1, (time - HOOP_FROM) / 300)), [HOOP_TO + 300, 0, "soft"]],
        rot: [[HOOP_FROM, 0], ...bake(HOOP_FROM + 40, HOOP_TO, 40, (time) => 9 * Math.cos(hoopAngle(time)) * Math.min(1, (time - HOOP_FROM) / 300)), [HOOP_TO + 380, 0, "settle"]],
        sy: [[HOOP_FROM, 1], ...bake(HOOP_FROM + 40, HOOP_TO, 40, (time) => 1 + 0.045 * Math.sin(2 * hoopAngle(time))), [HOOP_TO + 300, 1.06, "soft"], [HOOP_TO + 520, 0.93, "enter"], [HOOP_TO + 900, 1, "settle"]],
    },
    props: [
        { id: "back", kind: "hoop-back", move: hoop },
        { id: "front", kind: "hoop-front", move: hoop },
    ],
});

registerProp("mirror", {
    layer: "front",
    box: [-46, -52, 46, 92],
    draw: () =>
        `<rect class="mascot-dark" x="-7" y="40" width="14" height="52" rx="7"/><ellipse class="mascot-shade" rx="44" ry="50"/><ellipse class="mascot-paper" rx="34" ry="40"/><path class="mascot-line-main" stroke-width="7" d="M-18 -4L-4 -22M-6 10L16 -18"/>`,
});

export const idleMirror = defineClip({
    id: "idle.mirror",
    state: "idle",
    weight: "rare",
    duration: 8000,
    faces: [
        [200, "calm", 200],
        [1250, { open: 0.5, arcL: 0, arcR: 0, size: 1.1, sizeL: 1, sizeR: 1, mw: 12, m1: -8, m2: -2, mx: 6, my: 22 }, 180],
        [2350, { open: 1, arcL: 0, arcR: 1, size: 1.35, sizeL: 1.2, sizeR: 1, mw: 8, m1: -10, m2: 20, mx: -8, my: 24 }, 180],
        [3500, "grimace", 160],
        [4700, "doubt", 200],
        [5400, "wink", 160],
        [7500, "hi", 260],
    ],
    gaze: [[200, 18, 0, 200], [2350, 16, -4, 160], [3500, 17, 6, 160], [4700, 19, 0, 200], [6700, 0, 0, 220]],
    blinks: [1230, 2300, 3450, 4680],
    autoBlink: false,
    move: {
        k: step(200, 1, 0.8, 6600),
        x: step(200, 0, -58, 6600),
        rot: [[1200, 0], [1500, -9, "soft"], [2250, -9], [2600, 8, "soft"], [3400, 8], [3700, -4, "soft"], [4600, -4], [5000, 0, "soft"], [5350, 0], [5600, 10, "enter"], [6500, 10], [6900, 0, "settle"]],
        sy: [[1200, 1], [1500, 0.93, "soft"], [2250, 0.93], [2550, 1.12, "enter"], [3400, 1.1], [3650, 0.88, "enter"], [4600, 0.9], [5000, 1, "soft"], [5350, 0.94, "soft"], [5560, 1.07, "enter"], [6000, 1, "settle"]],
    },
    props: [
        {
            id: "mirror",
            kind: "mirror",
            move: {
                ...swell(420, 6500),
                x: [[420, 102]],
                y: [[420, -6]],
                rot: [[420, 24], [900, 8, "spring"], [5380, 8], [5500, 2, "enter"], [6000, 8, "settle"]],
            },
        },
    ],
});

registerProp("sun", {
    layer: "back",
    box: [-70, -70, 70, 70],
    draw: () =>
        `<g data-part="rays"><path class="mascot-line-lit" stroke-width="10" d="${Array.from({ length: 12 }, (_, index) => {
            const angle = (index * Math.PI) / 6;
            const at = (radius: number) => `${(Math.cos(angle) * radius).toFixed(1)} ${(Math.sin(angle) * radius).toFixed(1)}`;
            return `M${at(55)}L${at(66)}`;
        }).join("")}"/></g><circle class="mascot-lit" r="43"/>`,
    level: (node, value) => part(node, "rays")?.setAttribute("transform", `rotate(${value.toFixed(1)})`),
});

export const idleMorning = defineClip({
    id: "idle.morning",
    state: "idle",
    weight: "uncommon",
    cue: "morning",
    duration: 7600,
    faces: [
        [250, { open: 0.45, arcL: 0, arcR: 0, size: 1, sizeL: 1, sizeR: 1, mw: 18, m1: 10, m2: 10, mx: 0, my: 19 }, 300],
        [1900, "effort", 200],
        [2900, { open: 0.5, arcL: -1, arcR: 0, size: 1, sizeL: 1, sizeR: 1, mw: 18, m1: 13, m2: 13, mx: 2, my: 18 }, 200],
        [3800, "yawn", 260],
        [5000, "serene", 220],
        [5800, "bright", 220],
        [7100, "hi", 260],
    ],
    gaze: [[1300, 12, -10, 260], [1900, -4, 4, 180], [2900, 14, -10, 240], [3800, 0, -8, 240], [5000, 0, 0, 220]],
    blinks: [1000, 6900],
    autoBlink: false,
    move: {
        k: step(250, 1, 0.9, 6500),
        rot: [[1880, 0], [2150, -8, "soft"], [2850, -8], [3200, 0, "settle"], [4000, 0], [4300, -4, "sway"], [4700, 4, "sway"], [5050, 0, "sway"]],
        sy: [[250, 1], [900, 0.92, "soft"], [1880, 0.92], [2100, 0.86, "enter"], [3500, 0.95, "soft"], [4250, 1.24, "soft"], [4750, 1.26, "sway"], [5050, 0.88, "exit"], [5600, 1, "settle"]],
    },
    props: [
        {
            id: "sun",
            kind: "sun",
            move: {
                x: [[400, 48], [2000, 58, "soft"], [6300, 58]],
                y: [[400, 20], [2000, -74, "soft"], [6300, -74], [6800, 10, "exit"]],
                k: [[400, 0.7], [1900, 1, "soft"]],
                level: [[1400, 0], [6800, 60, "linear"]],
                show: shown(400, 6800),
            },
        },
    ],
});

registerProp("moon", {
    layer: "front",
    box: [-98, -28, 98, 48],
    draw: () => `<path class="mascot-lit" d="M-96 -24C-78 62 78 62 96 -24C54 16 -54 16 -96 -24Z"/>`,
});
registerProp("star", {
    layer: "back",
    box: [-14, -14, 14, 14],
    draw: () => `<path class="mascot-lit" d="M0 -14Q3 -3 14 0Q3 3 0 14Q-3 3 -14 0Q-3 -3 0 -14Z"/>`,
});

const ROCK = wave(1400, 6, 760, 5);

export const idleMoon = defineClip({
    id: "idle.moon",
    state: "idle",
    weight: "uncommon",
    cue: "night",
    duration: 8200,
    faces: [
        [250, "calm", 240],
        [1500, "serene", 300],
        [3600, "yawn", 260],
        [4600, "serene", 260],
        [6700, "bright", 220],
        [7700, "hi", 260],
    ],
    gaze: [[250, 0, 12, 200], [1000, -14, -14, 260], [1500, 0, 2, 260], [6600, 0, 0, 220]],
    blinks: [960],
    autoBlink: false,
    move: {
        k: step(250, 1, 0.8, 6900),
        y: [[250, 0], [700, -46, "rise"], [980, -24, "fall"], [6900, -24], [7380, 0, "soft"]],
        rot: [...ROCK],
        sy: [[250, 1], [420, 0.92, "soft"], [660, 1.08, "enter"], [980, 1], [1080, 0.88, "enter"], [1500, 0.97, "settle"], [3600, 0.97], [4100, 1.12, "soft"], [4700, 0.95, "soft"], [6900, 0.95], [7380, 1, "soft"]],
    },
    props: [
        {
            id: "moon",
            kind: "moon",
            move: {
                x: [[400, 0]],
                y: [[400, 104], [820, 46, "enter"], [980, 46], [1080, 53, "enter"], [1500, 48, "settle"], [6900, 48], [7300, 92, "exit"]],
                rot: [...ROCK],
                k: [[400, 0.2], [820, 0.9, "enter"], [6950, 0.9], [7300, 0.1, "exit"]],
                show: shown(400, 7300),
            },
        },
        ...[
            [-104, -92, 1700, 0.9],
            [108, -112, 2200, 1.2],
            [60, -140, 2700, 0.7],
        ].map(([x, y, at, k], index) => ({
            id: `star-${index}`,
            kind: "star",
            move: {
                x: [[0, x as number]] as Key[],
                y: [[0, y as number]] as Key[],
                k: [[at as number, 0], [(at as number) + 300, k as number, "spring"], [6500 + index * 100, k as number], [6760 + index * 100, 0, "exit"]] as Key[],
            },
        })),
    ],
});

export default [idleCookie, idleHide, idleYoyo, idleHoop, idleMirror, idleMorning, idleMoon];
