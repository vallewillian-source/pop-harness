import "../props";
import { defineClip, type Key, type PropUse } from "../../clip";
import { registerProp } from "../../props";
import { bake } from "../shapes";
import { part, shown, step, swell, wave } from "../kit";

registerProp("toolbox", {
    layer: "front",
    box: [-86, -78, 86, 0],
    draw: () =>
        `<path class="mascot-warm" d="M-84 -64Q-84 -70 -78 -70H78Q84 -70 84 -64V-10Q84 0 74 0H-74Q-84 0 -84 -10Z"/><rect class="mascot-dark" x="-84" y="-76" width="168" height="15" rx="6"/><rect class="mascot-paper" x="-16" y="-50" width="32" height="20" rx="5"/><rect class="mascot-shade" x="-8" y="-42" width="16" height="22" rx="4"/>`,
});
registerProp("screwdriver", {
    layer: "front",
    box: [-14, -96, 14, 0],
    draw: () => `<path class="mascot-main" d="M-5 -44H5V-10L8 0H-8L-5 -10Z"/><path class="mascot-good" d="M-12 -46Q-14 -96 0 -96Q14 -96 12 -46Q0 -38 -12 -46Z"/><path class="mascot-line-paper" stroke-width="5" d="M0 -84V-56"/>`,
});
registerProp("tool-nut", { layer: "front", box: [-18, -18, 18, 18], draw: () => `<path class="mascot-main" fill-rule="evenodd" d="M-9 -17H9L18 0L9 17H-9L-18 0ZM0 -7.5A7.5 7.5 0 1 0 0 7.5A7.5 7.5 0 1 0 0 -7.5Z"/>` });
registerProp("tool-spring", { layer: "front", box: [-14, -28, 14, 28], draw: () => `<path class="mascot-line-shade" stroke-width="7" d="M-9 -24L9 -17L-9 -9L9 -1L-9 7L9 15L-9 23"/>` });
registerProp("tool-duck", {
    layer: "front",
    box: [-26, -28, 28, 18],
    draw: () => `<path fill="#ffd75e" d="M-24 -4Q-14 0 -6 -6Q-10 -28 7 -28Q22 -28 20 -12Q26 4 14 14Q0 20 -14 14Q-24 8 -24 -4Z"/><path class="mascot-warm" d="M18 -20L32 -15L19 -10Z"/><circle fill="#16120a" cx="10" cy="-17" r="3.4"/>`,
});

const DIGS = [1050, 1900, 2750] as const;
const EUREKA = 3900;
const tossed = (kind: string, at: number, side: number, peak: number): PropUse => ({
    id: kind,
    kind,
    move: {
        x: [[at, side * 20], [at + 900, side * 128, "linear"]],
        y: [[at, 10], [at + 400, peak, "rise"], [at + 900, 84, "fall"]],
        rot: [[at, 0], [at + 900, side * 400, "linear"]],
        k: [[at, 0.5], [at + 180, 1, "enter"], [at + 720, 1], [at + 900, 0.2, "exit"]],
        show: shown(at, at + 900),
    },
});

export const usingToolbox = defineClip({
    id: "using.toolbox",
    still: 4400,
    state: "using",
    topic: "settings",
    weight: "uncommon",
    duration: 6900,
    faces: [
        [80, "calm", 200],
        [DIGS[0] - 200, "effort", 140],
        [DIGS[1] + 430, "doubt", 160],
        [DIGS[2] - 200, "effort", 140],
        [EUREKA - 60, "notice", 90],
        [EUREKA + 400, "cheer", 200],
        [6400, "hi", 260],
    ],
    gaze: [[80, 0, 14, 200], [DIGS[1] + 420, 16, -8, 180], [DIGS[2] - 200, 0, 14, 180], [EUREKA - 60, 0, -12, 120], [EUREKA + 700, 0, 0, 220]],
    blinks: [EUREKA + 330],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.8, 5800),
        y: [
            [80, 0],
            [560, -58, "soft"],
            ...DIGS.flatMap((at): Key[] => [[at - 200, -58], [at, -26, "soft"], [at + 200, -30], [at + 420, -62, "enter"], [at + 560, -58, "soft"]]),
            [EUREKA - 320, -58],
            [EUREKA - 160, -22, "soft"],
            [EUREKA, -66, "enter"],
            [EUREKA + 300, -58, "soft"],
            [5800, -58],
            [6280, 0, "soft"],
        ],
        rot: [...DIGS.flatMap((at, index): Key[] => [[at - 200, 0], [at, index % 2 ? 9 : -9, "soft"], [at + 420, 0, "settle"]]), ...wave(EUREKA + 420, 3, 150, 5, 0, 0.6)],
        sy: DIGS.flatMap((at): Key[] => [[at - 200, 1], [at, 0.9, "soft"], [at + 100, 0.96, "soft"], [at + 200, 0.9, "soft"], [at + 420, 1.08, "enter"], [at + 600, 1, "soft"]]),
    },
    props: [
        tossed("tool-nut", DIGS[0] + 120, 1, -140),
        tossed("tool-spring", DIGS[1] + 120, -1, -128),
        tossed("tool-duck", DIGS[2] + 120, 1, -134),
        {
            id: "screwdriver",
            kind: "screwdriver",
            move: {
                x: [[EUREKA - 60, 58], [EUREKA + 200, 86, "enter"], [5500, 86], [5800, 60, "exit"]],
                y: [[EUREKA - 60, 60], [EUREKA + 200, 22, "enter"], [EUREKA + 500, 28, "settle"], [5500, 28], [5800, 78, "exit"]],
                rot: [[EUREKA - 60, 0], [EUREKA + 260, 14, "spring"], [EUREKA + 700, 14], ...wave(EUREKA + 710, 3, 150, 6, 14).slice(1), [5800, 0, "soft"]],
                k: [[EUREKA - 60, 0.4], [EUREKA + 160, 1, "enter"], [5500, 1], [5800, 0.4, "exit"]],
                show: shown(EUREKA - 60, 5800),
            },
        },
        {
            id: "toolbox",
            kind: "toolbox",
            move: { ...swell(260, 5850), x: [[260, 0], ...DIGS.flatMap((at): Key[] => wave(at - 20, 3, 60, 2.4)).filter(([time]) => time > 260)], y: [[260, 90]] },
        },
    ],
});

const RAIL = { left: -168, fork: 14, top: 50, low: 82, right: 156 } as const;
const branch = (x: number) => {
    const u = Math.min(1, Math.max(0, (x - RAIL.fork) / 84));
    return RAIL.low + (RAIL.top - RAIL.low) * u * u * (3 - 2 * u);
};

registerProp("rails", {
    layer: "front",
    box: [-112, -40, 156, 12],
    draw: () =>
        `<path class="mascot-line-shade" stroke-width="10" d="M-108 0H150M${RAIL.fork} 0C${RAIL.fork + 40} 0 ${RAIL.fork + 44} -32 ${RAIL.fork + 84} -32H150"/><path data-part="up" class="mascot-line-good" stroke-width="10" visibility="hidden" d="M-108 0H${RAIL.fork}C${RAIL.fork + 40} 0 ${RAIL.fork + 44} -32 ${RAIL.fork + 84} -32H150"/>`,
    level: (node, value) => part(node, "up")?.setAttribute("visibility", value > 0.5 ? "visible" : "hidden"),
});
registerProp("engine", {
    layer: "front",
    box: [-34, -48, 34, 4],
    draw: () =>
        `<path class="mascot-warm" d="M-28 -46H-2V-26H14V-40H26V-26Q33 -24 33 -16V-8H-30V-42Q-30 -46 -28 -46Z"/><rect class="mascot-paper" x="-22" y="-39" width="13" height="12" rx="3"/><circle class="mascot-ink" cx="-17" cy="-5" r="9"/><circle class="mascot-ink" cx="6" cy="-5" r="9"/><circle class="mascot-ink" cx="25" cy="-5" r="7"/>`,
});

const DEPART = 1700;
const ARRIVE = 4100;
const trainX = (time: number) => {
    const u = (time - DEPART) / (ARRIVE - DEPART);
    return -76 + 188 * (u * u * (3 - 2 * u));
};

export const usingTrain = defineClip({
    id: "using.train",
    still: 3300,
    state: "using",
    topic: "flow",
    weight: "uncommon",
    duration: 6700,
    faces: [
        [80, "calm", 200],
        [1200, "wink", 160],
        [DEPART, "bright", 200],
        [ARRIVE, "cheer", 180],
        [6200, "hi", 260],
    ],
    gaze: [[80, -15, 13, 200], [800, 14, 14, 240], [1250, 17, 6, 160], [DEPART, -14, 14, 200], [DEPART + 300, 15, 11, 1900], [5400, 0, 0, 220]],
    blinks: [3000],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.8, 5500),
        y: step(80, 0, -58, 5500),
        x: step(80, 0, -14, 5500),
        rot: [[1150, 0], [1300, 11, "enter"], [1650, 0, "settle"], [DEPART + 200, -4, "soft"], [ARRIVE, 5, "sway"], [ARRIVE + 500, 0, "settle"]],
        sy: [[1150, 1], [1290, 0.92, "enter"], [1650, 1, "settle"], [ARRIVE - 60, 1], [ARRIVE + 60, 1.08, "enter"], [ARRIVE + 260, 0.95, "soft"], [ARRIVE + 700, 1, "settle"]],
    },
    props: [
        { id: "rails", kind: "rails", move: { ...swell(240, 5550, 0.96), x: [[240, 0]], y: [[240, RAIL.low]], level: [[1299, 0], [1300, 1, "hold"]] } },
        {
            id: "engine",
            kind: "engine",
            move: {
                x: [[500, -76], [DEPART, -76], ...bake(DEPART + 50, ARRIVE, 50, trainX)],
                y: [[500, RAIL.low - 5], [DEPART, RAIL.low - 5], ...bake(DEPART + 50, ARRIVE, 50, (time) => branch(trainX(time)) - 5 + 0.9 * Math.sin(time / 38))],
                rot: [[DEPART, 0], ...bake(DEPART + 50, ARRIVE, 50, (time) => (Math.atan2(branch(trainX(time) + 8) - branch(trainX(time) - 8), 16) * 180) / Math.PI)],
                k: [[500, 0], [780, 0.95, "enter"], [5500, 0.95], [5780, 0, "exit"]],
                stretch: [[640, 1.12], [820, 0.9, "soft"], [1100, 1, "settle"], [DEPART - 100, 1], [DEPART + 60, 0.93, "soft"], [DEPART + 400, 1, "settle"]],
            },
        },
    ],
});

registerProp("can", {
    layer: "front",
    box: [-20, -26, 26, 26],
    draw: () => `<path class="mascot-main" d="M-14 -26H18V26H-14Q-22 0 -14 -26Z"/><ellipse class="mascot-shade" cx="-14" rx="8" ry="26"/><path class="mascot-warm" d="M-3 -26H9V26H-3Z"/>`,
});
registerProp("can-far", {
    layer: "front",
    box: [-26, -26, 20, 26],
    draw: () => `<path class="mascot-main" d="M14 -26H-18V26H14Q22 0 14 -26Z"/><ellipse class="mascot-shade" cx="14" rx="8" ry="26"/><path class="mascot-sky" d="M3 -26H-9V26H3Z"/>`,
});
registerProp("can-cord", {
    layer: "front",
    leave: "fade",
    box: [0, -10, 62, 14],
    draw: () => `<path data-part="line" class="mascot-line-shade" stroke-width="5" d="M0 0H62"/>`,
    level: (node, value) => part(node, "line")?.setAttribute("d", `M0 0Q31 ${(value * 24).toFixed(1)} 62 0`),
});
registerProp("pulse", { layer: "front", leave: "fade", box: [-9, -9, 9, 9], draw: () => `<circle class="mascot-good" r="9"/>` });

const CORD = { from: 66, y: 14, span: 62 } as const;
const HEARD = [1300, 1750] as const;
const SAID = [3500, 3950] as const;
const pulse = (at: number, inward: boolean, id: string): PropUse => ({
    id,
    kind: "pulse",
    move: {
        x: [[at, inward ? CORD.from + CORD.span : CORD.from], [at + 420, inward ? CORD.from : CORD.from + CORD.span, "linear"]],
        y: [[at, CORD.y], [at + 420, CORD.y]],
        k: [[at, 0.4], [at + 120, 1, "enter"], [at + 320, 1], [at + 420, 0.4, "exit"]],
        show: shown(at, at + 420),
    },
});

export const usingCans = defineClip({
    id: "using.cans",
    still: 2100,
    state: "using",
    topic: "channel",
    weight: "uncommon",
    duration: 6600,
    faces: [
        [80, "calm", 200],
        [HEARD[0] + 300, "notice", 120],
        [2500, "bright", 200],
        ...SAID.flatMap((at): [number, "talk" | "calm", number][] => [[at - 140, "talk", 90], [at + 180, "calm", 120]]),
        [4700, "cheer", 200],
        [6100, "hi", 260],
    ],
    gaze: [[80, 15, 5, 200], [HEARD[0], 10, -8, 200], [2900, 14, 3, 200], [5300, 0, 0, 220]],
    blinks: [2470, 4680],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.8, 5400),
        x: step(80, 0, -56, 5400),
        rot: [[900, 0], [1200, 9, "soft"], [2350, 9], [2800, 0, "settle"], ...SAID.flatMap((at): Key[] => [[at - 200, 0], [at, 5, "enter"], [at + 220, 0, "soft"]]), ...wave(4750, 2, 150, 5)],
        sy: [...HEARD.flatMap((at): Key[] => [[at + 380, 1], [at + 430, 1.05, "enter"], [at + 449, 1.04, "soft"]]), [2350, 1, "soft"], ...SAID.flatMap((at): Key[] => [[at - 200, 1], [at, 1.08, "enter"], [at + 220, 1, "soft"]])],
    },
    props: [
        { id: "cord", kind: "can-cord", move: { x: [[0, CORD.from]], y: [[0, CORD.y]], level: [[620, 1], [1050, 0, "settle"], [5300, 0], [5450, 1, "soft"]], show: [[560, 0], [700, 1], [5380, 1], [5520, 0]] } },
        { id: "far", kind: "can-far", move: { ...swell(420, 5400), x: [[420, 136]], y: [[420, CORD.y]], rot: SAID.flatMap((at): Key[] => [[at + 400, 0], [at + 449, 7, "enter"], [at + 640, 0, "soft"]]).slice(0, 5) } },
        { id: "near", kind: "can", move: { ...swell(300, 5400), x: [[300, 44], [2500, 44], [2850, 38, "soft"]], y: [[300, CORD.y]], rot: HEARD.flatMap((at): Key[] => [[at + 400, 0], [at + 448, -6, "enter"]]).slice(0, 2).concat([[2100, 0, "settle"]]) } },
        ...HEARD.map((at, index) => pulse(at, true, `heard-${index}`)),
        ...SAID.map((at, index) => pulse(at, false, `said-${index}`)),
    ],
});

registerProp("dial", {
    layer: "front",
    box: [-26, -26, 26, 26],
    draw: () => `<circle class="mascot-shade" r="26"/><circle class="mascot-paper" r="19"/><path class="mascot-line-ink" stroke-width="7" d="M0 0V-11"/><path data-part="hour" class="mascot-line-warm" stroke-width="7" d="M0 0V-9"/>`,
    level: (node, value) => part(node, "hour")?.setAttribute("transform", `rotate(${(value * 30).toFixed(1)})`),
});

const SEATS = [-58, 0, 58] as const;
const ridge = (seat: number) => (seat === 0 ? -86 : -68);
const SWAPS = [
    [1700, 0, 1],
    [2900, 1, 2],
] as const;
const DIALS = [9, 3, 6] as const;
const seatsOf = (dial: number): { at: number; seat: number }[] => {
    const order = [0, 1, 2];
    const trace = [{ at: 0, seat: dial }];
    for (const [at, a, b] of SWAPS) {
        [order[a], order[b]] = [order[b] as number, order[a] as number];
        trace.push({ at, seat: order.indexOf(dial) });
    }
    return trace;
};

export const usingClocks = defineClip({
    id: "using.clocks",
    still: 4200,
    state: "using",
    topic: "calendar",
    weight: "uncommon",
    duration: 6700,
    faces: [
        [80, "calm", 200],
        [1200, "doubt", 200],
        ...SWAPS.flatMap(([at]): [number, "effort" | "hope", number][] => [[at - 140, "effort", 90], [at + 160, "hope", 140]]),
        [4000, "proud", 200],
        [6200, "hi", 260],
    ],
    gaze: [[80, 0, -17, 200], [1000, -14, -15, 240], [SWAPS[0][0] + 100, -6, -18, 200], [2500, 14, -15, 240], [SWAPS[1][0] + 100, 6, -18, 200], [4000, 0, -14, 220], [5600, 0, 0, 220]],
    blinks: [1180, 3950],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.82, 5700),
        y: step(80, 0, 8, 5700),
        sy: [...SWAPS.flatMap(([at]): Key[] => [[at - 260, 1], [at - 60, 0.85, "soft"], [at + 60, 1.1, "enter"], [at + 380, 1, "soft"], [at + 490, 0.92, "enter"], [at + 800, 1, "settle"]]), [4600, 1], [4760, 0.94, "soft"], [5100, 1, "settle"]],
        rot: SWAPS.flatMap(([at], index): Key[] => [[at - 260, 0], [at, index ? 6 : -6, "enter"], [at + 500, 0, "settle"]]),
    },
    props: DIALS.map((hour, dial): PropUse => {
        const trace = seatsOf(dial);
        const x: Key[] = [[400 + dial * 120, SEATS[dial] as number]];
        const y: Key[] = [[400 + dial * 120, ridge(SEATS[dial] as number) - 50], [660 + dial * 120, ridge(SEATS[dial] as number), "fall"], [760 + dial * 120, ridge(SEATS[dial] as number) - 7, "rise"], [860 + dial * 120, ridge(SEATS[dial] as number), "fall"]];
        trace.slice(1).forEach(({ at, seat }, index) => {
            const before = SEATS[(trace[index] as { seat: number }).seat] as number;
            const after = SEATS[seat] as number;
            const lift = before === after ? 10 : after > before ? 54 : 28;
            x.push([at, before], [at + 440, after, "linear"]);
            y.push([at, ridge(before)], [at + 220, ridge(0) - lift, "rise"], [at + 440, ridge(after), "fall"]);
        });
        return {
            id: `dial-${dial}`,
            kind: "dial",
            move: {
                x,
                y,
                level: [[0, hour]],
                rot: [[1500, 0], ...trace.slice(1).flatMap(({ at, seat }, index): Key[] => [[at, 360 * index], [at + 440, 360 * index + ((trace[index] as { seat: number }).seat === seat ? 0 : 360), "linear"], [at + 500, 360 * (index + 1), "hold"]])],
                k: [[400 + dial * 120, 0], [600 + dial * 120, 1, "enter"], [5650, 1], [5900, 0, "exit"]],
            },
        };
    }),
});

const BEADS = [
    { row: 0, seats: [-60, -36, -12], colour: "mascot-warm" },
    { row: 1, seats: [-60, -36], colour: "mascot-sky" },
];
registerProp("abacus", {
    layer: "front",
    box: [-86, -42, 86, 42],
    draw: () => `<rect class="mascot-line-shade" stroke-width="11" x="-80" y="-36" width="160" height="72" rx="10"/><path class="mascot-line-main" stroke-width="5" d="M-76 -15H76M-76 15H76"/>`,
});
for (const { colour } of BEADS) registerProp(`bead-${colour}`, { layer: "front", box: [-10, -13, 10, 13], draw: () => `<rect class="${colour}" x="-10" y="-13" width="20" height="26" rx="9"/>` });

const CLICKS = [1300, 1900, 2500, 3300] as const;
const MOVES = [
    { row: 0, bead: 2, to: 60 },
    { row: 1, bead: 1, to: 60 },
    { row: 0, bead: 1, to: 38 },
    { row: 1, bead: 0, to: 38 },
] as const;
const FRAME_Y = -112;

export const usingAbacus = defineClip({
    id: "using.abacus",
    still: 2700,
    state: "using",
    topic: "numbers",
    weight: "uncommon",
    duration: 6500,
    faces: [
        [80, "think", 200],
        [CLICKS[3] + 260, "notice", 110],
        [4100, "proud", 200],
        [6000, "hi", 260],
    ],
    gaze: [[80, -14, -15, 200], ...CLICKS.flatMap((at, index): [number, number, number, number][] => [[at, 16, index % 2 ? -13 : -17, 240], [at + 400, -13, index % 2 ? -17 : -13, 160]]).slice(0, 7), [4100, 0, -14, 200], [5500, 0, 0, 220]],
    blinks: [1050, 4080],
    autoBlink: false,
    move: {
        k: step(80, 1, 0.84, 5500),
        y: step(80, 0, 8, 5500),
        rot: [[900, 0], ...CLICKS.flatMap((at): Key[] => [[at - 60, -3, "soft"], [at + 200, 4, "enter"]]), [4100, 0, "settle"]],
        sy: [...CLICKS.flatMap((at): Key[] => [[at + 160, 1], [at + 230, 0.96, "enter"], [at + 440, 1, "soft"]]), [4600, 1], [4760, 0.93, "soft"], [5100, 1, "settle"]],
    },
    props: [
        { id: "abacus", kind: "abacus", move: { ...swell(300, 5550), x: [[300, 0]], y: [[300, FRAME_Y]] } },
        ...BEADS.flatMap(({ row, seats, colour }) =>
            seats.map((seat, bead): PropUse => {
                const index = MOVES.findIndex((move) => move.row === row && move.bead === bead);
                const at = CLICKS[index] ?? 0;
                const move = MOVES[index];
                return {
                    id: `bead-${row}-${bead}`,
                    kind: `bead-${colour}`,
                    move: {
                        x: move === undefined ? [[0, seat]] : [[at, seat], [at + 200, move.to, "exit"], [at + 260, move.to - 3, "rise"], [at + 320, move.to, "fall"]],
                        y: [[0, FRAME_Y + (row === 0 ? -15 : 15)]],
                        k: [[380 + bead * 50, 0], [640 + bead * 50, 1, "enter"], [5480, 1], [5700, 0, "exit"]],
                    },
                };
            }),
        ),
    ],
});

export default [usingToolbox, usingTrain, usingCans, usingClocks, usingAbacus];
