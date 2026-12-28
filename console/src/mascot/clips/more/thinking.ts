import "../props";
import { defineClip, type Key } from "../../clip";
import { registerProp } from "../../props";
import { fall, hop, part, shown, spring, step, swell, wave } from "../kit";

const KNOB = "a11 11 0 1 0 0 14";
const JOIN = "a11 11 0 1 1 0 14";

registerProp("jigsaw-left", {
    layer: "front",
    box: [-34, -34, 48, 34],
    draw: () => `<path class="mascot-sky" d="M-26 -30H22Q28 -30 28 -24V-7${JOIN}V24Q28 30 22 30H-26Q-32 30 -32 24V-24Q-32 -30 -26 -30Z"/>`,
});
registerProp("jigsaw-right", {
    layer: "front",
    box: [-32, -34, 34, 34],
    draw: () => `<path class="mascot-warm" d="M-26 -30H26Q32 -30 32 -24V24Q32 30 26 30H-26Q-32 30 -32 24V7${KNOB.replace("14", "-14")}V-24Q-32 -30 -26 -30Z"/>`,
});

const TRY = 1700;
const LOCK = 4350;

export const thinkingJigsaw = defineClip({
    id: "thinking.jigsaw",
    still: 5200,
    state: "thinking",
    weight: "uncommon",
    duration: 6800,
    faces: [
        [80, "think", 220],
        [TRY, "effort", 90],
        [TRY + 420, "doubt", 200],
        [LOCK, "notice", 80],
        [LOCK + 420, "proud", 200],
        [6250, "hi", 260],
    ],
    gaze: [[80, 0, -16, 200], [TRY + 400, 14, -15, 220], [3200, 8, -17, 300], [LOCK, 0, -14, 90], [6000, 0, 0, 220]],
    blinks: [1250, 2650],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.86, 5700),
        y: step(80, 0, 8, 5700),
        rot: [[TRY + 380, 0], [2600, 7, "soft"], [3100, 7], [3900, -6, "sway"], [LOCK - 40, -3, "soft"], [LOCK + 500, 0, "settle"]],
        sy: [[TRY - 120, 1], [TRY + 40, 0.92, "enter"], [TRY + 480, 1, "settle"], [LOCK - 160, 1.05, "soft"], [LOCK + 60, 0.88, "enter"], [LOCK + 560, 1, "settle"], [5000, 1], ...spring(5250, 0.92, 1.06, 90).slice(1)],
    },
    props: [
        {
            id: "left",
            kind: "jigsaw-left",
            move: {
                x: [[300, -74], [800, -58, "enter"], [TRY - 220, -58], [TRY, -39, "exit"], [TRY + 260, -62, "enter"], [LOCK - 230, -62], [LOCK, -30, "exit"], [5700, -30]],
                y: [[300, -96], [800, -108, "enter"], [TRY + 80, -108], [TRY + 420, -104, "sway"], [LOCK, -106, "sway"], ...hop(5160, 14, -106, 120).slice(1)],
                rot: [[300, -20], [800, 0, "spring"], [TRY, 0], [TRY + 120, -10, "enter"], [TRY + 700, 0, "settle"], [LOCK, 0], [LOCK + 80, 3, "enter"], [LOCK + 500, 0, "settle"]],
                k: [[300, 0], [620, 0.92, "enter"], [5750, 0.92], [6030, 0, "exit"]],
            },
        },
        {
            id: "right",
            kind: "jigsaw-right",
            move: {
                x: [[420, 78], [920, 62, "enter"], [TRY - 220, 62], [TRY, 41, "exit"], [TRY + 260, 68, "enter"], [LOCK - 230, 62], [LOCK, 27, "exit"], [5700, 27]],
                y: [[420, -96], [920, -108, "enter"], [TRY + 80, -108], [TRY + 420, -112, "sway"], [LOCK, -106, "sway"], ...hop(5160, 14, -106, 120).slice(1)],
                rot: [[420, 110], [920, 90, "spring"], [TRY, 90], [TRY + 120, 102, "enter"], [TRY + 700, 90, "settle"], [3150, 90], [3450, 45, "soft"], [3560, 45], [3900, 0, "settle"], [LOCK, 0], [LOCK + 80, 3, "enter"], [LOCK + 500, 0, "settle"]],
                k: [[420, 0], [740, 0.92, "enter"], [5750, 0.92], [6030, 0, "exit"]],
            },
        },
    ],
});

registerProp("yarn", {
    layer: "front",
    box: [-34, -34, 34, 34],
    draw: () =>
        `<circle class="mascot-warm" r="34"/><path class="mascot-line-paper" stroke-width="5" d="M-27 -10Q-2 -30 24 -14M-30 6Q0 -14 30 4M-22 21Q4 2 27 17M-12 -30Q-24 0 -10 30M8 -31Q-2 0 12 30"/>`,
});
registerProp("thread", {
    layer: "front",
    leave: "fade",
    box: (level) => [-4, -12, level + 4, 12],
    draw: () => `<path data-part="line" class="mascot-line-warm" stroke-width="7" d="M0 0h.1"/>`,
    level: (node, value) => {
        const reach = Math.max(0.1, value);
        const dip = Math.min(12, reach / 8);
        part(node, "line")?.setAttribute("d", `M0 0C${(reach * 0.3).toFixed(1)} ${dip.toFixed(1)} ${(reach * 0.6).toFixed(1)} ${(-dip).toFixed(1)} ${reach.toFixed(1)} 0`);
    },
});

const PULLS = [1500, 2500, 3500] as const;
const YARN_X = [-70, -20, 30, 84] as const;

export const thinkingYarn = defineClip({
    id: "thinking.yarn",
    still: 3300,
    state: "thinking",
    weight: "uncommon",
    duration: 6500,
    faces: [
        [80, "doubt", 220],
        [1100, "think", 200],
        [PULLS[2] + 700, "notice", 120],
        [4700, "proud", 200],
        [6000, "hi", 260],
    ],
    gaze: [[80, -14, -15, 220], [PULLS[0], -5, -17, 500], [PULLS[1], 6, -17, 500], [PULLS[2], 17, -14, 500], [4700, 0, -12, 240], [5700, 0, 0, 220]],
    blinks: [1080, 2350, 4680],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.86, 5400),
        y: step(80, 0, 6, 5400),
        rot: [[300, 0], [900, -8, "soft"], ...PULLS.flatMap((at, index): Key[] => [[at, -8 + index * 6], [at + 700, -2 + index * 6, "sway"]]), [4700, 0, "settle"]],
        sy: PULLS.flatMap((at): Key[] => [[at, 1], [at + 250, 0.95, "soft"], [at + 700, 1.02, "soft"], [at + 900, 1, "soft"]]),
    },
    props: [
        {
            id: "thread",
            kind: "thread",
            move: {
                x: [[0, YARN_X[0] - 32]],
                y: [[0, -81]],
                rot: [[0, 0]],
                level: [[PULLS[0], 0], ...PULLS.flatMap((at, index): Key[] => [[at + 1, YARN_X[index]! - YARN_X[0] + (index === 0 ? 0 : 20)], [at + 700, YARN_X[index + 1]! - YARN_X[0] + 26, "sway"]]), [4700, 162, "soft"], [5400, 162], [5700, 0, "exit"]],
                show: shown(PULLS[0], 5700),
            },
        },
        {
            id: "yarn",
            kind: "yarn",
            move: {
                x: [[300, YARN_X[0]], ...PULLS.flatMap((at, index): Key[] => [[at, YARN_X[index]!], [at + 700, YARN_X[index + 1]!, "sway"]])],
                y: [...fall(400, -140, -108, 12, 220), [PULLS[0], -108], [PULLS[0] + 700, -104, "sway"], [PULLS[1] + 700, -99, "sway"], [PULLS[2] + 700, -90, "sway"]],
                rot: [[PULLS[0], 0], ...PULLS.map((at, index): Key => [at + 700, 150 * (index + 1) + index * 40, "sway"])],
                k: [[380, 0], [560, 1, "enter"], ...PULLS.flatMap((at, index): Key[] => [[at, 1 - index * 0.24], [at + 700, index === 2 ? 0 : 0.76 - index * 0.24, "sway"]])],
            },
        },
    ],
});

const TILE = 44;
registerProp("chess", {
    layer: "front",
    box: [-90, -4, 90, 20],
    draw: () =>
        `<rect class="mascot-dark" x="-92" y="-3" width="184" height="24" rx="7"/>${[0, 1, 2, 3].map((index) => `<rect class="${index % 2 ? "mascot-shade" : "mascot-paper"}" x="${-88 + index * TILE}" y="0" width="${TILE}" height="13"/>`).join("")}`,
});
registerProp("pawn", {
    layer: "front",
    box: [-19, -58, 19, 0],
    draw: () => `<path class="mascot-paper" stroke="#2a3036" stroke-width="5" stroke-linejoin="round" d="M-17 -2Q-17 -13 -9 -16Q-4 -24 -5 -32H-9V-37H-5A13 13 0 1 1 5 -37H9V-32H5Q4 -24 9 -16Q17 -13 17 -2Z"/>`,
});
registerProp("rook", {
    layer: "front",
    box: [-19, -52, 19, 0],
    draw: () => `<path class="mascot-warm" stroke="#2a3036" stroke-width="5" stroke-linejoin="round" d="M-17 -2Q-17 -13 -10 -16V-32L-16 -38V-50H-8V-44H-4V-50H4V-44H8V-50H16V-38L10 -32V-16Q17 -13 17 -2Z"/>`,
});

const MOVE = 1500;
const REGRET = 3000;
const FINAL = 4600;

export const thinkingChess = defineClip({
    id: "thinking.chess",
    still: 2600,
    state: "thinking",
    weight: "uncommon",
    duration: 7000,
    faces: [
        [80, "think", 220],
        [MOVE + 440, "proud", 180],
        [REGRET - 300, "notice", 100],
        [REGRET + 200, "grimace", 160],
        [3900, "think", 200],
        [FINAL + 420, "wink", 180],
        [6450, "hi", 260],
    ],
    gaze: [[80, -10, 13, 200], [900, 10, 13, 260], [MOVE, -8, 13, 200], [REGRET - 320, 14, 13, 120], [REGRET, -6, 13, 200], [3900, 13, 13, 240], [FINAL, -4, 13, 200], [5100, 0, 0, 220]],
    blinks: [1300, 3850],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.86, 5900),
        y: step(80, 0, -40, 5900),
        rot: [[600, 0], [1000, 5, "soft"], [MOVE - 200, 5], [MOVE + 200, -4, "soft"], [REGRET - 320, 0, "soft"], [REGRET - 100, 7, "enter"], [REGRET + 500, -6, "soft"], [3900, 0, "settle"], [FINAL + 420, 0], [FINAL + 620, 8, "enter"], [5700, 8], [6100, 0, "soft"]],
        sy: [[MOVE + 360, 1], [MOVE + 440, 0.95, "enter"], [MOVE + 800, 1, "settle"], [REGRET - 320, 1], [REGRET - 180, 1.12, "enter"], [REGRET + 200, 0.9, "soft"], [3900, 1, "settle"], [FINAL + 360, 1], [FINAL + 440, 0.9, "enter"], [FINAL + 900, 1, "settle"]],
    },
    props: [
        { id: "board", kind: "chess", move: { ...swell(220, 5950), x: [[220, 0]], y: [[220, 74]] } },
        {
            id: "rook",
            kind: "rook",
            move: {
                x: [[600, 66], [FINAL + 380, 66], [FINAL + 700, 108, "rise"]],
                y: [...fall(560, 10, 75, 10, 240), [FINAL + 380, 75], [FINAL + 540, 40, "rise"], [FINAL + 760, 92, "fall"]],
                rot: [[FINAL + 380, 0], [FINAL + 760, 110, "linear"]],
                k: [[560, 0], [720, 1, "enter"], [FINAL + 700, 1], [FINAL + 860, 0, "exit"]],
            },
        },
        {
            id: "pawn",
            kind: "pawn",
            move: {
                x: [[700, -66], [MOVE, -66], [MOVE + 380, -22, "soft"], [REGRET, -22], [REGRET + 380, -66, "soft"], [FINAL, -66], [FINAL + 400, 66, "soft"]],
                y: [...fall(660, 10, 75, 10, 240), ...hop(MOVE, 22, 75, 190), ...hop(REGRET, 22, 75, 190), ...hop(FINAL, 42, 75, 200)],
                k: [[660, 0], [820, 1, "enter"], [6000, 1], [6260, 0, "exit"]],
                stretch: [[MOVE + 380, 1.06], [MOVE + 440, 0.86, "enter"], [MOVE + 700, 1, "settle"], [FINAL + 400, 1.06], [FINAL + 460, 0.82, "enter"], [FINAL + 760, 1, "settle"]],
            },
        },
    ],
});

registerProp("steam", {
    layer: "back",
    leave: "fade",
    box: [-26, -26, 26, 26],
    draw: () => `<path class="mascot-glass" d="M-14 16A13 13 0 0 1 -17 -8A16 16 0 0 1 12 -14A15 15 0 0 1 14 16Z"/>`,
});

const WHISTLE = 2700;
const PUFFS = Array.from({ length: 7 }, (_, index) => WHISTLE + index * 190);

export const thinkingKettle = defineClip({
    id: "thinking.kettle",
    still: 3400,
    state: "thinking",
    weight: "rare",
    duration: 6500,
    faces: [
        [80, "think", 220],
        [900, "serious", 200],
        [1700, "effort", 200],
        [WHISTLE, { open: 1, arcL: -1, arcR: -1, size: 1.05, sizeL: 1, sizeR: 1, mw: 7, m1: -9, m2: 10, mx: 0, my: 22 }, 80],
        [4350, "serene", 240],
        [5200, "bright", 200],
        [6000, "hi", 260],
    ],
    gaze: [[80, 0, -15, 200], [900, 0, 3, 240], [4350, 0, 0, 200]],
    blinks: [760],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.9, 5400),
        x: [[1200, 0], ...Array.from({ length: 28 }, (_, index): Key => [1250 + index * 52, (index % 2 ? -1 : 1) * (0.6 + index * 0.09), "linear"]), [WHISTLE + 1350, 0, "soft"]],
        sy: [[300, 1], [WHISTLE - 200, 0.84, "sway"], [WHISTLE, 0.8, "soft"], [WHISTLE + 110, 1.16, "enter"], [WHISTLE + 1200, 1.12], [4300, 0.86, "soft"], [5100, 1, "settle"]],
        y: [[WHISTLE, 0], [WHISTLE + 120, -12, "rise"], [WHISTLE + 260, 0, "fall"]],
        rot: wave(4500, 3, 300, 4, 0, 0.5),
    },
    props: [
        ...PUFFS.map((at, index) => ({
            id: `puff-${index}`,
            kind: "steam",
            move: {
                x: [[at, index % 2 ? 9 : -9], [at + 760, (index % 2 ? 46 : -46) + (index % 3) * 6, "rise"]] as Key[],
                y: [[at, -72], [at + 760, -138 - (index % 3) * 6, "rise"]] as Key[],
                rot: [[at, 0], [at + 760, index % 2 ? 40 : -40, "linear"]] as Key[],
                k: [[at, 0.3], [at + 460, 1, "rise"], [at + 760, 0.7, "soft"]] as Key[],
                show: [[at - 1, 0], [at, 1, "hold"], [at + 460, 1], [at + 760, 0]] as Key[],
            },
        })),
    ],
});

const FIGURES = {
    "figure-2": "M-13 -16Q-11 -29 1 -29Q14 -29 13 -15Q12 -6 -13 25H15",
    "figure-5": "M13 -28H-9L-11 -6Q14 -13 14 8Q14 26 -4 26Q-13 26 -16 19",
    "figure-7": "M-14 -27H14Q-2 0 -4 26",
    "figure-plus": "M-14 0H14M0 -14V14",
} as const;
for (const [kind, line] of Object.entries(FIGURES)) {
    registerProp(kind, { layer: "front", box: [-22, -34, 22, 32], draw: () => `<path class="mascot-line-main" stroke-width="12" d="${line}"/>` });
}
registerProp("strike", {
    layer: "front",
    leave: "fade",
    box: (level) => [-6, -6, level + 6, 6],
    draw: () => `<path data-part="line" class="mascot-line-warm" stroke-width="11" d="M0 0h.1"/>`,
    level: (node, value) => part(node, "line")?.setAttribute("d", `M0 0h${Math.max(0.1, value).toFixed(1)}`),
});

const CUT = 2750;
const SUM_AT = 4150;
const sign = (kind: string, id: string, at: number, x: number, out: number, lift = 0) => ({
    id,
    kind,
    move: {
        x: [[0, x]] as Key[],
        y: [[at, -80], [at + 380, -120, "enter"], [out, -120], [out + 260, -120 - lift, "exit"]] as Key[],
        rot: [[at, -14], [at + 500, 0, "spring"]] as Key[],
        k: [[at, 0], [at + 300, 0.95, "enter"], [out, 0.95], [out + 260, 0, "exit"]] as Key[],
    },
});

export const thinkingSums = defineClip({
    id: "thinking.sums",
    still: 2000,
    state: "thinking",
    weight: "rare",
    duration: 6800,
    faces: [
        [80, "think", 220],
        [CUT - 500, "doubt", 200],
        [CUT + 400, "serious", 160],
        [SUM_AT, "notice", 90],
        [SUM_AT + 500, "cheer", 200],
        [6250, "hi", 260],
    ],
    gaze: [[80, -15, -15, 200], [900, -2, -17, 260], [1500, 15, -15, 260], [CUT - 60, 8, -16, 80], [CUT + 260, 20, -14, 260], [3500, -10, -16, 240], [SUM_AT, 0, -16, 120], [5900, 0, 0, 220]],
    blinks: [1300, 3450],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.84, 5800),
        y: step(80, 0, 8, 5800),
        rot: [[400, 0], [800, -6, "soft"], [1700, 6, "sway"], [CUT - 60, -5, "soft"], [CUT + 260, 8, "exit"], [3500, 0, "settle"]],
        sy: [[SUM_AT - 200, 1], [SUM_AT - 40, 0.88, "soft"], [SUM_AT + 100, 1.12, "enter"], [SUM_AT + 700, 1, "settle"]],
    },
    props: [
        sign("figure-2", "two", 400, -66, SUM_AT - 260),
        sign("figure-plus", "plus", 800, -10, SUM_AT - 260),
        sign("figure-7", "wrong", 1200, 50, CUT + 420, -30),
        {
            id: "strike",
            kind: "strike",
            move: { x: [[0, 20]], y: [[0, -104]], rot: [[0, -26]], level: [[CUT, 0], [CUT + 230, 66, "exit"]], show: [[CUT - 1, 0], [CUT, 1, "hold"], [CUT + 420, 1], [CUT + 620, 0]] },
        },
        sign("figure-5", "right", CUT + 620, 50, SUM_AT - 260),
        sign("figure-7", "total", SUM_AT, 0, 5700, 14),
    ],
});

export default [thinkingJigsaw, thinkingYarn, thinkingChess, thinkingKettle, thinkingSums];
