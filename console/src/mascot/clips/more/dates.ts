import "../props";
import { defineClip, type Key } from "../../clip";
import { registerProp } from "../../props";
import { AMBER_BASE, AMBER_TOP, INK, REST_BODY } from "../../geometry";
import { bake } from "../shapes";
import { hop, part, shown, step, swell, wave } from "../kit";
import { confetti } from "./moments";

const CORK = 700;
const SURF = 1900;
const BEAT = 520;
const HOPS = Array.from({ length: 7 }, (_, index) => SURF + index * BEAT);
const SHORE = SURF + 7 * BEAT;
const WAVELENGTH = 120;

registerProp("sea", {
    layer: "front",
    box: [-150, -22, 150, 26],
    draw: () => `<path data-part="swell" class="mascot-sky" d="M0 0Z"/>`,
    level: (node, value) => {
        const shift = value * WAVELENGTH;
        let d = "M-150 26";
        for (let x = -150; x <= 150; x += 6) {
            const crest = (0.5 + 0.5 * Math.cos(((x + shift) / WAVELENGTH) * 2 * Math.PI)) ** 1.7;
            const edge = Math.sin((Math.min(1, (150 - Math.abs(x)) / 44) * Math.PI) / 2);
            d += `L${x} ${(26 - (12 + 30 * crest) * edge).toFixed(1)}`;
        }
        part(node, "swell")?.setAttribute("d", `${d}L150 26Z`);
    },
});
registerProp("bottle", {
    layer: "front",
    box: [-20, -92, 20, 0],
    draw: () => `<path class="mascot-good" d="M-9 -88H9V-62Q20 -54 20 -42V-6Q20 0 14 0H-14Q-20 0 -20 -6V-42Q-20 -54 -9 -62Z"/><rect class="mascot-paper" x="-20" y="-34" width="40" height="20"/><path class="mascot-paper" d="M-10 -90H10V-74H-10Z"/>`,
});
registerProp("cork", { layer: "front", box: [-10, -14, 10, 8], draw: () => `<path class="mascot-tan" d="M-10 -8Q-10 -14 0 -14Q10 -14 10 -8L6 -4V8H-6V-4Z"/>` });

export const dateNewYear = defineClip({
    id: "date.new-year",
    state: "idle",
    cue: "new-year",
    weight: "rare",
    duration: SHORE + 2500,
    faces: [
        [80, "hope", 200],
        [CORK - 160, "grimace", 120],
        [CORK + 60, "cheer", 120],
        [SURF - 200, "effort", 160],
        [SURF + 180, "bright", 160],
        [SHORE - BEAT * 2, "cheer", 160],
        [SHORE + 700, "proud", 200],
        [SHORE + 2000, "hi", 260],
    ],
    gaze: [[80, 18, 6, 160], [CORK, 14, -16, 120], [SURF - 300, 15, 13, 200], [SHORE, 0, 0, 220]],
    blinks: [SURF - 320],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.8, SHORE + 1000),
        x: [[80, 0], [540, -26, "soft"], [1500, -26], [SURF - 60, 0, "soft"]],
        y: [[1500, 0], [SURF - 60, -10, "soft"], ...HOPS.flatMap((at): Key[] => [[at, -10], [at + 170, -66, "rise"], [at + 340, -10, "fall"]]), [SHORE + 300, -10], [SHORE + 700, 0, "soft"]],
        sy: [[CORK - 200, 1], [CORK - 40, 0.9, "soft"], [CORK + 90, 1.1, "enter"], [CORK + 600, 1, "settle"], ...HOPS.flatMap((at): Key[] => [[at - 90, 1, "soft"], [at, 0.86, "soft"], [at + 110, 1.1, "enter"], [at + 340, 1.02, "soft"], [at + 400, 0.88, "enter"]]), [SHORE + 300, 1, "settle"], [SHORE + 1000, 1], [SHORE + 1160, 0.92, "soft"], [SHORE + 1500, 1, "settle"]],
        rot: [[CORK - 40, 0], [CORK + 100, -7, "enter"], [1400, 0, "settle"], [SURF, 0], ...HOPS.map((at, index): Key => [at + 170, index % 2 ? 6 : -6, "sway"]), [SHORE + 200, 0, "sway"]],
    },
    props: [
        { id: "bottle", kind: "bottle", move: { ...swell(160, 1400), x: [[160, 98]], y: [[160, 88]], rot: [[CORK - 260, 0], ...wave(CORK - 250, 3, 60, 4).slice(1), [CORK + 60, 6, "enter"], [CORK + 500, 0, "settle"]] } },
        {
            id: "cork",
            kind: "cork",
            move: {
                x: [[380, 98], [CORK, 98], [CORK + 700, 30, "linear"]],
                y: [[380, 6], [CORK, 6], [CORK + 420, -158, "rise"], [CORK + 700, -128, "fall"]],
                rot: [[CORK, 0], [CORK + 700, -420, "linear"]],
                k: [[340, 0], [460, 1, "enter"], [CORK + 560, 1], [CORK + 700, 0, "exit"]],
            },
        },
        ...confetti(CORK + 20, { x: 98, y: 0 }),
        { id: "sea", kind: "sea", move: { x: [[0, 0]], y: [[1450, 120], [SURF - 60, 82, "enter"], [SHORE + 200, 82], [SHORE + 560, 112, "exit"]], level: [[SURF - 460, 0.6], [SHORE + 500, 0.6 + 460 / BEAT + 7.96, "linear"]], show: [[1450, 0], [SURF - 160, 1], [SHORE + 320, 1], [SHORE + 560, 0]] } },
    ],
});

registerProp("mask", {
    layer: "front",
    box: [-78, -84, 78, 28],
    draw: () => "",
    under: () =>
        `<path class="mascot-warm" d="M-10 -24C-34 -46 -30 -76 -14 -82C-2 -72 0 -44 -2 -24Z"/><path class="mascot-good" d="M10 -24C34 -46 30 -76 14 -82C2 -72 0 -44 2 -24Z"/><path class="mascot-sky" d="M0 -20C24 -36 60 -34 78 -22C76 10 58 28 34 26C16 24 10 8 0 8C-10 8 -16 24 -34 26C-58 28 -76 10 -78 -22C-60 -34 -24 -36 0 -20Z"/><circle class="mascot-paper" cx="-34" r="19"/><circle class="mascot-paper" cx="34" r="19"/>`,
});

const SAMBA = 1300;
const STEP = 230;
const SAMBA_END = SAMBA + STEP * 16;

export const dateCarnival = defineClip({
    id: "date.carnival",
    state: "idle",
    cue: "carnival",
    weight: "rare",
    duration: SAMBA_END + 1700,
    faces: [
        [80, "hope", 200],
        [900, "bright", 200],
        [SAMBA + STEP * 8, "cheer", 200],
        [SAMBA_END, "wink", 160],
        [SAMBA_END + 1200, "hi", 260],
    ],
    gaze: [[80, 0, -16, 200], [900, 0, 0, 160]],
    blinks: [SAMBA + 700],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.88, SAMBA_END + 700),
        x: [[SAMBA, 0], ...Array.from({ length: 16 }, (_, index): Key => [SAMBA + (index + 1) * STEP, index === 15 ? 0 : (index % 2 ? -1 : 1) * (index < 8 ? 14 : 22), "sway"])],
        rot: [[SAMBA, 0], ...Array.from({ length: 16 }, (_, index): Key => [SAMBA + (index + 1) * STEP, index === 15 ? 0 : (index % 2 ? 1 : -1) * 8, "sway"])],
        y: [[SAMBA, 0], ...Array.from({ length: 16 }, (_, index): Key[] => [[SAMBA + index * STEP + STEP / 2, -9, "rise"], [SAMBA + (index + 1) * STEP, 0, "fall"]]).flat()],
        sy: [[SAMBA, 1], ...Array.from({ length: 16 }, (_, index): Key[] => [[SAMBA + index * STEP + STEP / 2, 1.05, "sway"], [SAMBA + (index + 1) * STEP, 0.94, "sway"]]).flat(), [SAMBA_END + 400, 1, "settle"]],
    },
    props: [
        {
            id: "mask",
            kind: "mask",
            anchor: "face",
            follow: 0,
            move: { x: [[0, 0]], y: [[300, -84], [760, 4, "fall"], [840, -4, "rise"], [920, 0, "fall"], [SAMBA_END + 700, 0], [SAMBA_END + 1050, -80, "exit"]], rot: [[300, -16], [800, 0, "soft"]], k: [[300, 0.4], [500, 1, "enter"], [SAMBA_END + 760, 1], [SAMBA_END + 1050, 0, "exit"]], show: shown(300, SAMBA_END + 1050) },
        },
        ...confetti(SAMBA + STEP * 8, { x: 0, y: -60 }),
    ],
});

registerProp("egg", {
    layer: "front",
    box: [-44, -100, 44, 0],
    draw: () => `<g data-part="whole"><path class="mascot-sky" d="M0 -100C26 -100 44 -62 44 -38C44 -14 26 0 0 0C-26 0 -44 -14 -44 -38C-44 -62 -26 -100 0 -100Z"/><path class="mascot-line-paper" stroke-width="9" d="M-36 -34L-24 -44L-12 -34L0 -44L12 -34L24 -44L36 -34"/><path class="mascot-line-paper" stroke-width="12" d="M-14 -72h.01M12 -76h.01M-20 -15h.01M0 -13h.01M20 -15h.01"/></g><path data-part="crack" class="mascot-line-ink" stroke-width="5" visibility="hidden" d="M-34 -52L-20 -60L-9 -49L3 -60L15 -50L30 -58"/>`,
    level: (node, value) => part(node, "crack")?.setAttribute("visibility", value > 0.5 ? "visible" : "hidden"),
});
registerProp("egg-cup", { layer: "front", box: [-46, -48, 46, 0], draw: () => `<path class="mascot-sky" d="M-43 -48L-30 -38L-18 -50L-4 -38L10 -50L24 -38L43 -48C44 -14 26 0 0 0C-26 0 -44 -14 -43 -48Z"/><path class="mascot-line-paper" stroke-width="12" d="M-20 -15h.01M0 -13h.01M20 -15h.01"/>` });
registerProp("egg-cap", { layer: "front", box: [-44, -56, 44, 8], draw: () => `<path class="mascot-sky" d="M-42 -2L-30 8L-18 -4L-4 8L10 -4L24 8L42 -2C40 -26 22 -54 0 -54C-22 -54 -40 -26 -42 -2Z"/><path class="mascot-line-paper" stroke-width="12" d="M-13 -28h.01M12 -32h.01"/>` });
registerProp("chick", {
    layer: "front",
    box: [-32, -58, 36, 4],
    draw: () => `<g transform="translate(0 -26) scale(.3)"><path fill="${AMBER_TOP}" stroke="${AMBER_BASE}" stroke-width="12" d="${REST_BODY}"/><circle fill="${INK}" cx="-34" cy="-14" r="17"/><circle fill="${INK}" cx="34" cy="-14" r="17"/><path fill="${INK}" stroke="${INK}" stroke-width="14" stroke-linejoin="round" d="M-30 18C-18 42 18 42 30 18Z"/></g>`,
});

const KNOCKS = [1300, 1900, 2500] as const;
const HATCH = 3050;
const EGG_X = 0;

export const dateEaster = defineClip({
    id: "date.easter",
    state: "idle",
    cue: "easter",
    weight: "rare",
    duration: 8600,
    faces: [
        [80, "calm", 200],
        [KNOCKS[0], "notice", 120],
        [KNOCKS[2] + 60, "doubt", 160],
        [HATCH, "notice", 80],
        [HATCH + 700, "cheer", 200],
        [5800, "proud", 200],
        [8050, "hi", 260],
    ],
    gaze: [[80, 0, 14, 200], [6900, 0, 0, 220]],
    blinks: [2250, HATCH + 660, 6880],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.84, 7200),
        y: [[80, 0], [540, -72, "soft"], [HATCH, -72], [HATCH + 180, -86, "rise"], [HATCH + 420, -72, "fall"], ...[4700, 5200].flatMap((at): Key[] => hop(at, 12, -72, 120)), [7200, -72], [7680, 0, "soft"]],
        sy: [...KNOCKS.flatMap((at): Key[] => [[at, 1], [at + 100, 1.05, "enter"], [at + 380, 1, "soft"]]), [HATCH, 1], [HATCH + 120, 1.1, "enter"], [HATCH + 480, 0.92, "enter"], [HATCH + 900, 1, "settle"]],
        rot: [[KNOCKS[2] + 100, 0], [KNOCKS[2] + 350, 7, "soft"], [HATCH, 0, "enter"], ...wave(5300, 4, 190, 5, 0, 0.4)],
    },
    props: [
        { id: "egg", kind: "egg", move: { x: [[240, EGG_X]], y: [[240, 90]], k: [[240, 0], [540, 0.95, "enter"]], stretch: [[400, 1.12], [560, 0.92, "soft"], [900, 1, "settle"]], rot: [[KNOCKS[0], 0], ...KNOCKS.flatMap((at, index): Key[] => wave(at + 1, 4, 55, 5 + index * 2).slice(1))], level: [[KNOCKS[2] - 1, 0], [KNOCKS[2], 1, "hold"]], show: shown(240, HATCH) } },
        {
            id: "chick",
            kind: "chick",
            move: {
                x: [[0, EGG_X]],
                y: [[HATCH, 70], [HATCH + 300, 57, "enter"], ...[4700, 5200].flatMap((at): Key[] => hop(at + 60, 9, 57, 130)), [7000, 57], [7250, 72, "exit"]],
                rot: [[HATCH + 500, 0], ...wave(HATCH + 600, 4, 170, 8).slice(1)],
                k: [[HATCH, 0.8], [HATCH + 260, 1.1, "spring"], [7050, 1.1], [7300, 0, "exit"]],
                show: shown(HATCH, 7300),
            },
        },
        { id: "cup", kind: "egg-cup", move: { x: [[0, EGG_X]], y: [[0, 90]], k: [[HATCH, 0.95], [7050, 0.95], [7300, 0, "exit"]], rot: [[HATCH, 0], ...wave(HATCH + 1, 4, 60, 5).slice(1)], show: shown(HATCH, 7300) } },
        {
            id: "cap",
            kind: "egg-cap",
            move: {
                x: [[HATCH, EGG_X], [HATCH + 900, 106, "linear"]],
                y: [[HATCH, 44], [HATCH + 330, -30, "rise"], [HATCH + 900, 84, "fall"]],
                rot: [[HATCH, 0], [HATCH + 900, 150, "linear"]],
                k: [[HATCH, 0.95], [HATCH + 760, 0.9], [HATCH + 1000, 0, "exit"]],
                show: shown(HATCH, HATCH + 1000),
            },
        },
    ],
});

const FLAGS = ["mascot-warm", "mascot-sky", "mascot-good", "mascot-paper", "mascot-warm", "mascot-sky"];
registerProp("bunting", {
    layer: "back",
    box: [-124, -6, 124, 54],
    draw: () =>
        `<path class="mascot-line-shade" stroke-width="5" d="M-122 -4Q0 30 122 -4"/>${FLAGS.map((colour, index) => {
            const x = -100 + index * 40;
            const y = 13 - 17 * (x / 122) ** 2 - 1;
            return `<path class="${colour}" d="M${x - 14} ${y.toFixed(1)}H${x + 14}V${(y + 34).toFixed(1)}L${x} ${(y + 23).toFixed(1)}L${x - 14} ${(y + 34).toFixed(1)}Z"/>`;
        }).join("")}`,
});
registerProp("bonfire", {
    layer: "front",
    box: [-40, -58, 40, 6],
    draw: () => `<g data-part="flame"><path class="mascot-warm" d="M-26 -6C-34 -30 -14 -36 -14 -52C2 -46 4 -36 8 -30C12 -34 12 -40 12 -44C28 -30 32 -14 24 -6Z"/><path class="mascot-lit" d="M-12 -6C-16 -20 -4 -22 -2 -34C10 -26 16 -14 12 -6Z"/></g><path class="mascot-line-shade" stroke-width="12" stroke="#935f35" d="M-30 0L30 -8M30 0L-30 -8"/>`,
    level: (node, value) => part(node, "flame")?.setAttribute("transform", `translate(0 -4) scale(${(1 - value * 0.07).toFixed(3)} ${(1 + value * 0.14).toFixed(3)}) translate(0 4)`),
});
registerProp("straw-hat", {
    layer: "front",
    box: [-84, -50, 84, 14],
    draw: () => `<path fill="#e3c46d" d="M-44 2Q-46 -48 0 -48Q46 -48 44 2Z"/><path class="mascot-warm" d="M-45 -10Q0 2 45 -10V2H-45Z"/><path fill="#e3c46d" d="M-82 4Q-60 -4 -44 0Q0 8 44 0Q60 -4 82 4L72 10L62 6L50 13L36 8L20 14L0 9L-20 14L-36 8L-50 13L-62 6L-72 10Z"/>`,
});

const REEL = 1500;
const REEL_TURN = 1500;
const REEL_END = REEL + REEL_TURN * 3;
const reel = (time: number) => ((time - REEL) / REEL_TURN) * 2 * Math.PI;
const easeIn = (time: number) => Math.min(1, (time - REEL) / 400) * Math.min(1, (REEL_END - time) / 400);

export const dateJune = defineClip({
    id: "date.june",
    state: "idle",
    cue: "june",
    weight: "rare",
    duration: REEL_END + 1900,
    faces: [
        [80, "hope", 200],
        [1000, "bright", 200],
        [REEL + REEL_TURN, "cheer", 200],
        [REEL_END, "wink", 160],
        [REEL_END + 1400, "hi", 260],
    ],
    gaze: [[80, 0, -17, 200], [900, 0, 10, 200], [REEL, 0, 0, 200]],
    blinks: [REEL + 900],
    autoBlink: false,
    move: {
        k: [[80, 1], [540, 0.8, "soft"], [REEL, 0.8], ...bake(REEL + 50, REEL_END, 50, (time) => 0.8 - 0.05 * easeIn(time) * (1 - Math.cos(reel(time)))), [REEL_END + 900, 0.8], [REEL_END + 1360, 1, "soft"]],
        x: [[REEL, 0], ...bake(REEL + 50, REEL_END, 50, (time) => 58 * Math.sin(reel(time)) * easeIn(time))],
        y: [[80, 0], [540, -14, "soft"], [REEL, -14], ...bake(REEL + 50, REEL_END, 50, (time) => -14 - 9 * easeIn(time) * (1 - Math.cos(reel(time))) - 8 * Math.abs(Math.sin(reel(time) * 2)) * easeIn(time)), [REEL_END + 900, -14], [REEL_END + 1360, 0, "soft"]],
        rot: [[REEL, 0], ...bake(REEL + 50, REEL_END, 50, (time) => 8 * Math.cos(reel(time) * 2) * easeIn(time))],
        sy: [[REEL, 1], ...bake(REEL + 50, REEL_END, 50, (time) => 1 + 0.05 * Math.cos(reel(time) * 4 + Math.PI) * easeIn(time)), [REEL_END + 100, 1], [REEL_END + 260, 0.92, "soft"], [REEL_END + 700, 1, "settle"]],
    },
    props: [
        { id: "bunting", kind: "bunting", move: { x: [[0, 0]], y: [[200, -168], [640, -146, "spring"], [REEL_END + 900, -146], [REEL_END + 1200, -176, "exit"]], k: [[200, 0.5], [500, 1, "enter"], [REEL_END + 900, 1], [REEL_END + 1200, 0.2, "exit"]], rot: wave(700, 14, 420, 1.6), show: shown(200, REEL_END + 1200) } },
        { id: "hat", kind: "straw-hat", anchor: "head", follow: 0, move: { y: [[500, -50], [820, 8, "fall"], [900, 13, "enter"], [1200, 9, "settle"], [REEL_END + 900, 9], [REEL_END + 1200, -30, "soft"]], k: [[500, 0.4], [680, 1, "enter"], [REEL_END + 900, 1], [REEL_END + 1200, 0, "exit"]], show: shown(500, REEL_END + 1200) } },
        { id: "bonfire", kind: "bonfire", move: { ...swell(700, REEL_END + 900), x: [[700, 0]], y: [[700, 94]], level: [[700, 0], ...Array.from({ length: Math.floor((REEL_END + 300) / 170) }, (_, index): Key => [870 + index * 170, index % 2 ? 0 : 1, "sway"])] } },
    ],
});

registerProp("thanks", {
    layer: "front",
    box: [-56, -40, 56, 40],
    draw: () =>
        `<rect class="mascot-paper" stroke="#84909a" stroke-width="5" x="-54" y="-38" width="108" height="76" rx="9"/><path data-part="heart" class="mascot-warm" d="M0 22C-26 4 -24 -20 -9 -20C-3 -20 0 -15 0 -12C0 -15 3 -20 9 -20C24 -20 26 4 0 22Z"/><path class="mascot-line-main" stroke-width="7" d="M-42 -24H-32M32 -24H42M-42 26H-32M32 26H42"/>`,
    level: (node, value) => part(node, "heart")?.setAttribute("transform", `scale(${(1 + value * 0.22).toFixed(3)})`),
});

export const dateCustomer = defineClip({
    id: "date.customer",
    state: "idle",
    cue: "customer",
    weight: "rare",
    duration: 7600,
    faces: [
        [80, "wink", 200],
        [900, "effort", 160],
        [1700, "bright", 200],
        [2700, "proud", 200],
        [4200, "hope", 200],
        [5300, "cheer", 200],
        [7100, "hi", 260],
    ],
    gaze: [[80, -14, 8, 200], [900, 0, 14, 200], [2700, 0, 0, 200], [4200, 0, 13, 200], [4800, 0, 0, 200]],
    blinks: [2680, 4180],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.86, 6200),
        y: step(80, 0, -46, 6200),
        rot: [[300, 0], [800, -7, "soft"], [1300, 4, "soft"], [1900, 0, "settle"], ...wave(5350, 4, 160, 5, 0, 0.5)],
        sy: [[800, 1], [1150, 0.88, "soft"], [1450, 1.08, "enter"], [2000, 1, "settle"], [2650, 1], [2900, 0.86, "soft"], [3300, 0.88], [3700, 1, "settle"]],
        dy: [[2650, 0], [2900, 8, "soft"], [3300, 8], [3650, 0, "soft"]],
    },
    props: [
        {
            id: "thanks",
            kind: "thanks",
            move: {
                x: [[1150, 0]],
                y: [[1150, 40], [1500, 66, "enter"], [2200, 60, "soft"], [6200, 60], [6500, 80, "exit"]],
                rot: [[1150, -20], [1500, 6, "enter"], [2100, -3, "settle"]],
                k: [[1150, 0.1], [1500, 0.8, "enter"], [2200, 1.12, "soft"], [6200, 1.12], [6500, 0, "exit"]],
                level: [[2300, 0], ...[2900, 3500, 4300, 4900, 5500].flatMap((at): Key[] => [[at - 200, 0], [at - 60, 1, "soft"], [at + 200, 0, "soft"]])],
                show: shown(1150, 6500),
            },
        },
    ],
});

registerProp("top", {
    layer: "front",
    box: [-46, -56, 46, 4],
    draw: () => `<path class="mascot-line-shade" stroke-width="9" d="M0 -46V-54M0 -6V0"/><path class="mascot-warm" d="M-44 -40Q-44 -48 -36 -48H36Q44 -48 44 -40Q40 -20 6 -4H-6Q-40 -20 -44 -40Z"/><path data-part="band" class="mascot-line-paper" stroke-width="8" stroke-dasharray="18 12" d="M-38 -32H38"/>`,
    level: (node, value) => part(node, "band")?.setAttribute("stroke-dashoffset", (value * 30).toFixed(1)),
});

const WIND = 1100;
const WHIRR = 3900;
const SPINS = 5;
const spun = (time: number) => {
    const u = Math.min(1, Math.max(0, (time - WIND) / (WHIRR - WIND)));
    return (u < 0.25 ? 2 * u * u : u - 0.125) * (SPINS / 0.875) * 2 * Math.PI;
};
const facing = (): Key[] => {
    const keys: Key[] = [[WIND, 1]];
    let front = true;
    for (let time = WIND; time <= WHIRR; time += 2) {
        const now = Math.cos(spun(time)) >= 0;
        if (now === front) continue;
        front = now;
        keys.push([time, front ? 1 : 0, "hold"]);
    }
    return keys;
};

export const dateChildren = defineClip({
    id: "date.children",
    state: "idle",
    cue: "children",
    weight: "rare",
    duration: 7700,
    faces: [
        [80, "hope", 200],
        [700, "effort", 160],
        [WIND + 60, "cheer", 160],
        [WHIRR, "notice", 100],
        [5100, { open: 1, arcL: 0, arcR: 0, size: 1.1, sizeL: 1.2, sizeR: 0.85, mw: 14, m1: -5, m2: 6, mx: 0, my: 21 }, 160],
        [5800, "cheer", 200],
        [7200, "hi", 260],
    ],
    gaze: [[80, 0, 14, 200], [900, 0, 0, 160], [WHIRR + 1100, 0, 0, 160]],
    blinks: [5760, 7100],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.76, 5700),
        y: [[80, 0], [560, -70, "soft"], [760, -54, "fall"], [WHIRR + 500, -54], [WHIRR + 700, -88, "rise"], [WHIRR + 960, 0, "fall"]],
        x: [[WHIRR, 0], ...bake(WHIRR + 40, WHIRR + 500, 40, (time) => 9 * Math.sin((time - WHIRR) / 55) * ((time - WHIRR) / 500)), [WHIRR + 960, -34, "linear"], [5700, -34], [6180, 0, "soft"]],
        wide: [[WIND, 1], ...bake(WIND + 16, WHIRR, 16, (time) => Math.max(0.07, Math.abs(Math.cos(spun(time))))), [WHIRR + 40, 1]],
        veil: facing(),
        rot: [[WHIRR, 0], ...bake(WHIRR + 40, WHIRR + 500, 40, (time) => 9 * Math.sin((time - WHIRR) / 55) * ((time - WHIRR) / 500)), [WHIRR + 960, 0, "soft"], ...wave(5000, 4, 170, 7, 0, 0.7).slice(1)],
        sy: [[640, 1], [780, 0.88, "enter"], [WIND, 1, "settle"], [WHIRR + 900, 1.05, "soft"], [WHIRR + 1040, 0.8, "enter"], [WHIRR + 1500, 1, "settle"]],
        dx: [[5000, 0], ...bake(5040, 5700, 40, (time) => 8 * Math.sin((time - 5000) / 70) * ((5700 - time) / 700))],
    },
    props: [
        {
            id: "top",
            kind: "top",
            move: {
                x: [[240, 0], [WHIRR + 500, 0], [WHIRR + 1100, 74, "soft"], [WHIRR + 1500, 84, "soft"]],
                y: [[240, 90], [WHIRR + 500, 90], [WHIRR + 1100, 72, "soft"]],
                rot: [[WHIRR, 0], ...bake(WHIRR + 40, WHIRR + 500, 40, (time) => 12 * Math.sin((time - WHIRR) / 55) * ((time - WHIRR) / 500)), [WHIRR + 1100, 74, "fall"], [WHIRR + 1300, 66, "soft"], [WHIRR + 1500, 72, "soft"]],
                k: [[240, 0], [540, 1, "enter"], [5900, 1], [6150, 0, "exit"]],
                level: [[WIND, 0], [WHIRR, 24, "linear"], [WHIRR + 1100, 28, "rise"]],
            },
        },
    ],
});

registerProp("ghost", {
    layer: "front",
    box: [-116, -90, 118, 108],
    draw: () => "",
    under: () => `<path class="mascot-paper" d="M-114 92C-118 10 -98 -90 0 -90C98 -90 118 10 116 92Q116 110 97 101Q78 90 60 101Q42 112 24 101Q0 88 -24 101Q-42 112 -60 101Q-76 90 -95 101Q-114 110 -114 92Z"/><path fill="none" stroke="#b4bec7" stroke-width="6" stroke-linecap="round" d="M-70 40V68M70 40V68M-8 56V72"/>`,
});

const BOO = 3500;

export const dateHalloween = defineClip({
    id: "date.halloween",
    state: "idle",
    cue: "halloween",
    weight: "rare",
    duration: 7600,
    faces: [
        [80, "calm", 200],
        [560, { open: 1, arcL: 0, arcR: 0, size: 1.4, sizeL: 1, sizeR: 1, mw: 0.5, m1: 0, m2: 0, mx: 0, my: 6 }, 100],
        [BOO, { open: 1.15, arcL: 0, arcR: 0, size: 1.6, sizeL: 1, sizeR: 1, mw: 15, m1: -16, m2: 26, mx: 0, my: 26 }, 90],
        [5000, "cheer", 180],
        [7100, "hi", 260],
    ],
    gaze: [[80, 0, -16, 180], [700, 0, 0, 160], [1500, -16, -2, 300], [2400, 16, -2, 400], [BOO - 100, 0, 0, 120]],
    blinks: [2100],
    autoBlink: false,
    move: {
        k: [[80, 1], [540, 0.88, "soft"], [BOO - 40, 0.86], [BOO + 140, 1.02, "enter"], [BOO + 900, 0.88, "soft"], [6200, 0.88], [6680, 1, "soft"]],
        y: [[700, 0], [1200, -20, "sway"], [1900, -6, "sway"], [2600, -22, "sway"], [BOO - 250, -4, "sway"], [BOO + 120, -30, "enter"], [BOO + 700, -14, "soft"], [4700, 0, "soft"]],
        x: [[700, 0], [1500, -16, "sway"], [2600, 16, "sway"], [BOO - 200, 0, "sway"]],
        sy: [[540, 1], [680, 0.94, "enter"], [1000, 1, "settle"], [BOO - 260, 1], [BOO - 60, 0.86, "soft"], [BOO + 110, 1.14, "enter"], [BOO + 700, 1, "soft"], [5000, 1], [5160, 0.9, "soft"], [5600, 1, "settle"]],
        rot: [[700, 0], [1500, -6, "sway"], [2600, 6, "sway"], [BOO - 200, 0, "sway"], ...wave(5100, 5, 130, 6, 0, 0.6)],
    },
    props: [
        {
            id: "ghost",
            kind: "ghost",
            anchor: "head",
            follow: 0,
            move: {
                x: [[260, 0], [4500, 0], [4950, 60, "rise"]],
                y: [[260, -8], [600, 84, "fall"], [700, 78, "soft"], [4500, 78], [4950, 0, "rise"]],
                rot: [[260, 8], [620, 0, "soft"], [4500, 0], [4950, 26, "soft"]],
                k: [[260, 0.5], [560, 1, "enter"], [4600, 1], [4950, 0.35, "exit"]],
                show: [[259, 0], [260, 1, "hold"], [4800, 1], [4950, 0]],
            },
        },
    ],
});

registerProp("santa-hat", {
    layer: "front",
    box: [-68, -66, 100, 40],
    draw: () => `<path class="mascot-warm" d="M-52 6C-50 -36 -20 -62 14 -60C50 -58 74 -30 84 14C70 2 62 -6 50 -8L52 8Z"/><path class="mascot-paper" d="M-60 0H56Q66 0 66 9Q66 18 56 18H-60Q-70 18 -70 9Q-70 0 -60 0Z"/><circle class="mascot-paper" cx="84" cy="20" r="15"/>`,
});
registerProp("bauble", {
    layer: "front",
    box: [-19, -30, 19, 19],
    draw: () => `<rect class="mascot-tan" x="-6" y="-28" width="12" height="11" rx="3"/><circle class="mascot-warm" r="19"/><path fill="none" stroke="#fff" stroke-width="5.5" stroke-linecap="round" d="M-10 -4Q-9 -10 -3 -12"/>`,
});

registerProp("nose", { layer: "front", box: [-14, -14, 14, 14], draw: () => `<circle class="mascot-warm" r="14"/><circle cx="-4.5" cy="-5" r="3.6" fill="#fff"/>` });

const NOSE = 3100;

export const dateChristmas = defineClip({
    id: "date.christmas",
    state: "idle",
    cue: "christmas",
    weight: "rare",
    duration: 8300,
    faces: [
        [80, "hope", 200],
        [760, "bright", 180],
        [1700, "notice", 140],
        [NOSE, "effort", 90],
        [NOSE + 400, { open: 1, arcL: 0, arcR: 0, size: 1.1, sizeL: 1, sizeR: 1, mw: 14, m1: 8, m2: 8, mx: 0, my: 27 }, 160],
        [NOSE + 1500, "cheer", 200],
        [6400, "proud", 200],
        [7800, "hi", 260],
    ],
    gaze: [[80, 0, -17, 200], [760, 0, 0, 160], [1500, 16, -14, 200], [2300, 4, -14, 300], [NOSE + 420, 0, 6, 160], [NOSE + 1400, 0, 0, 160]],
    blinks: [NOSE + 380, NOSE + 1000, 6380],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.88, 6900),
        y: step(80, 0, 10, 6900),
        sy: [[520, 1], [640, 0.88, "enter"], [1100, 1, "settle"], [NOSE - 40, 1], [NOSE + 60, 0.9, "enter"], [NOSE + 500, 1, "settle"], [NOSE + 1500, 1], [NOSE + 1660, 0.92, "soft"], [NOSE + 2000, 1, "settle"]],
        rot: [[2100, 0], [2700, -4, "soft"], [NOSE + 60, 4, "enter"], [NOSE + 500, 0, "settle"], ...wave(NOSE + 1500, 6, 170, 7, 0, 0.5)],
    },
    props: [
        { id: "hat", kind: "santa-hat", anchor: "head", follow: 0, move: { x: [[0, -4]], y: [[260, -60], [560, 4, "fall"], [650, 10, "enter"], [1000, 5, "settle"], [6900, 5], [7200, -40, "soft"]], rot: [[260, -14], [700, -5, "settle"]], k: [[260, 0.4], [440, 1, "enter"], [6900, 1], [7200, 0, "exit"]], show: shown(260, 7200) } },
        {
            id: "bauble",
            kind: "bauble",
            move: { x: [[1400, 74], [1900, 92, "sway"], [2350, 66, "sway"], [NOSE, 0, "exit"]], y: [[1400, -150], [1900, -104, "soft"], [2350, -112, "sway"], [NOSE, 14, "fall"]], rot: [[1400, 16], [1900, -14, "sway"], [2350, 12, "sway"], [NOSE, 0, "soft"]], k: [[1400, 0], [1650, 1, "enter"]], show: shown(1400, NOSE) },
        },
        {
            id: "nose",
            kind: "nose",
            anchor: "face",
            follow: 0,
            move: { y: [[0, 13]], k: [[NOSE, 1.3], [NOSE + 260, 1, "settle"], [6600, 1], [6850, 0, "exit"]], show: shown(NOSE, 6850) },
        },
    ],
});

export default [dateNewYear, dateCarnival, dateEaster, dateJune, dateCustomer, dateChildren, dateHalloween, dateChristmas];
