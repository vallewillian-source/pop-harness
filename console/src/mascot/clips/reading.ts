import "./props";
import { defineClip, type Key } from "../clip";
import { registerProp } from "../props";
import { part, step } from "./kit";

const START = 2100;
const SWEEP = 860;
const LOOP = SWEEP * 4 + 700;

const rows = [0, 1].flatMap((page) =>
    [0, 1, 2, 3].map((row) => ({ at: START + page * LOOP + row * SWEEP, y: 1 + row * 3.4, short: row === 3 })),
);

const gaze = rows.flatMap(({ at, y, short }): [number, number, number, number][] => [
    [at, -13, y, 170],
    [at + 260, -4, y, 120],
    [at + 470, 5, y, 120],
    ...(short ? [] : [[at + 670, 13, y, 120] as [number, number, number, number]]),
]);

const END = START + 2 * LOOP;

const counter: Key[] = [[START - 60, 0]];
for (const { at } of rows) {
    counter.push(
        [at + 40, counter.length === 1 ? 0 : -7],
        [at + 210, 7, "soft"],
        [at + 300, 7],
        [at + 420, 2, "soft"],
        [at + 510, 2],
        [at + 630, -3, "soft"],
        [at + 710, -3],
        [at + 830, -7, "soft"],
    );
}
counter.push([END + 60, -7], [END + 260, 0, "soft"]);

export const readingGlasses = defineClip({
    id: "reading.glasses",
    still: 2080,
    state: "reading",
    weight: "common",
    duration: END + 1500,
    loop: [START + LOOP - 60, END - 60],
    faces: [
        [60, "notice", 200],
        [700, "effort", 80],
        [1080, "calm", 220],
        [START - 160, "read", 260],
        [START + 4 * SWEEP + 60, "calm", 200],
        [START + LOOP - 300, "read", 220],
        [START + LOOP + 4 * SWEEP + 60, "calm", 200],
        [END - 300, "read", 220],
        [END + 380, "bright", 240],
        [END + 1100, "hi", 260],
    ],
    gaze: [
        [60, 0, -16, 180],
        [720, 0, 3, 90],
        [1180, 0, -3, 220],
        ...gaze,
        [END + 60, 0, -4, 200],
        [END + 460, 0, -15, 200],
        [END + 1050, 0, 0, 220],
    ],
    blinks: [1250, START + 4 * SWEEP - 60, START + LOOP + 4 * SWEEP - 60],
    autoBlink: false,
    move: {
        sy: [
            [80, 1],
            [300, 1.05, "soft"],
            [700, 1.05],
            [780, 0.86, "enter"],
            [1240, 1, "settle"],
            [START + 4 * SWEEP + 20, 1],
            [START + 4 * SWEEP + 220, 0.93, "soft"],
            [START + LOOP - 80, 1, "settle"],
            [START + LOOP + 4 * SWEEP + 20, 1],
            [START + LOOP + 4 * SWEEP + 220, 0.93, "soft"],
            [END - 80, 1, "settle"],
            [END + 280, 1],
            [END + 460, 0.88, "soft"],
            [END + 620, 1.07, "enter"],
            [END + 1100, 1, "settle"],
        ],
        rot: [
            [1260, 0],
            [1370, -6, "soft"],
            [1500, 6, "sway"],
            [1630, -4, "sway"],
            [1900, 0, "settle"],
            [START, 0],
            [START + 3 * SWEEP, 3, "sway"],
            [START + LOOP - 120, 0, "soft"],
            [START + LOOP, 0],
            [START + LOOP + 3 * SWEEP, 3, "sway"],
            [END - 120, 0, "soft"],
        ],
    },
    props: [
        {
            id: "glasses",
            kind: "glasses",
            anchor: "face",
            follow: 9,
            move: {
                x: [[60, 0], ...counter],
                y: [
                    [260, -98],
                    [700, 1, "fall"],
                    [840, -11, "rise"],
                    [980, 6, "fall"],
                    [1500, 6],
                    [1640, -2, "soft"],
                    [1860, 0, "settle"],
                    [END + 440, 0],
                    [END + 760, -84, "rise"],
                    [END + 960, -118, "soft"],
                ],
                rot: [
                    [260, -26],
                    [700, 5, "soft"],
                    [980, 11, "soft"],
                    [1360, 11],
                    [1500, -5, "soft"],
                    [1880, 0, "settle"],
                    [END + 440, 0],
                    [END + 960, 34, "soft"],
                ],
                k: [
                    [260, 0],
                    [440, 1, "enter"],
                    [END + 640, 1],
                    [END + 960, 0, "exit"],
                ],
            },
        },
    ],
});

const leaf = (angle: number): string => {
    const reach = Math.cos(angle) * 74;
    const lift = Math.sin(angle) * 50;
    const bend = Math.sin(angle) * 14 + 10 * Math.abs(Math.cos(angle));
    return `M0 0Q${(reach * 0.45).toFixed(1)} ${(-lift * 0.75 - bend).toFixed(1)} ${reach.toFixed(1)} ${(-lift - 3).toFixed(1)}V${(35 - lift).toFixed(1)}Q${(reach * 0.45).toFixed(1)} ${(38 - lift * 0.75 - bend).toFixed(1)} 0 38Z`;
};

registerProp("book", {
    layer: "front",
    box: [-86, -62, 86, 48],
    draw: (detailed) =>
        `<path class="mascot-warm" d="M-86 2Q-86 -6 -78 -6H78Q86 -6 86 2V38Q86 46 78 46H10Q0 50 -10 46H-78Q-86 46 -86 38Z"/><path class="mascot-paper" d="${leaf(Math.PI)}"/><path class="mascot-paper" d="${leaf(0)}"/><path class="mascot-line-main" stroke-width="${detailed ? 5 : 7}" d="M-60 7Q-36 -2 -16 7M-60 21Q-36 12 -16 21M60 7Q36 -2 16 7M60 21Q36 12 16 21"/><path data-part="leaf" class="mascot-paper" stroke="var(--mascot-shade)" stroke-width="4" stroke-linejoin="round" visibility="hidden"/>`,
    level: (node, value) => {
        const turn = value % 1;
        const page = part(node, "leaf");
        page?.setAttribute("visibility", turn < 0.01 || turn > 0.99 ? "hidden" : "visible");
        page?.setAttribute("d", leaf(turn * Math.PI));
    },
});

registerProp("puff", {
    layer: "front",
    leave: "fade",
    box: [-4, -14, 34, 17],
    draw: () => `<path class="mascot-line-main" stroke-width="7" d="M0 -8Q12 -13 28 -9M4 3H30M0 12Q12 15 22 11"/>`,
});

const PAGES = [2300, 4300];

export const readingBook = defineClip({
    id: "reading.book",
    still: 1500,
    state: "reading",
    weight: "common",
    duration: 7600,
    faces: [
        [60, "calm", 220],
        [900, "read", 220],
        ...PAGES.flatMap((at): [number, "effort" | "blow" | "read", number][] => [
            [at - 330, "effort", 160],
            [at, "blow", 120],
            [at + 620, "read", 220],
        ]),
        [6150, "bright", 220],
        [7050, "hi", 280],
    ],
    gaze: [
        [200, 0, 13, 200],
        [950, -13, 13, 180],
        [1250, -5, 14, 150],
        [1550, 6, 14, 150],
        [1800, 14, 13, 150],
        [2300, 13, 13, 120],
        [2480, -12, 9, 380],
        [2950, -13, 13, 160],
        [3250, -4, 14, 150],
        [3550, 6, 14, 150],
        [3800, 14, 13, 150],
        [4300, 13, 13, 120],
        [4480, -12, 9, 380],
        [4950, -13, 13, 160],
        [5250, -4, 14, 150],
        [5550, 7, 14, 150],
        [6150, 0, 2, 200],
        [6900, 0, 0, 220],
    ],
    blinks: [1500, 3500, 5900],
    autoBlink: false,
    move: {
        k: step(100, 1, 0.76, 6450),
        y: [[100, 0], [560, -34, "soft"], [6450, -34], [6930, 0, "soft"]],
        rot: PAGES.flatMap((at): Key[] => [
            [at - 330, 0],
            [at - 40, -7, "soft"],
            [at + 130, 7, "enter"],
            [at + 700, 0, "soft"],
        ]),
        sy: [
            [600, 1],
            [760, 0.94, "soft"],
            [1100, 1, "settle"],
            ...PAGES.flatMap((at): Key[] => [
                [at - 330, 1],
                [at - 40, 1.12, "soft"],
                [at + 130, 0.9, "enter"],
                [at + 420, 0.94, "soft"],
                [at + 900, 1, "settle"],
            ]),
        ],
    },
    props: [
        {
            id: "book",
            kind: "book",
            move: {
                y: [[240, 118], [640, 92, "enter"], [760, 98, "soft"], [6300, 98], [6430, 90, "rise"], [6760, 120, "exit"]],
                x: [[240, 0], [6760, 0]],
                k: [[240, 0], [600, 1, "enter"], [6430, 1], [6760, 0, "exit"]],
                stretch: [[600, 1.08], [760, 0.94, "enter"], [1100, 1, "settle"]],
                level: PAGES.flatMap((at, index): Key[] => [
                    [at + 90, index],
                    [at + 360, index + 0.42, "rise"],
                    [at + 640, index + 1, "fall"],
                ]),
            },
        },
        ...PAGES.map((at, index) => ({
            id: `puff-${index}`,
            kind: "puff",
            move: {
                x: [[at + 20, 8], [at + 330, 44, "enter"]] as Key[],
                y: [[at + 20, 36], [at + 330, 62, "enter"]] as Key[],
                rot: [[at, 34]] as Key[],
                k: [[at + 20, 0.4], [at + 200, 1, "enter"]] as Key[],
                show: [[at + 10, 0], [at + 20, 1, "hold"], [at + 230, 1], [at + 380, 0, "soft"]] as Key[],
            },
        })),
    ],
});

registerProp("scroll", {
    layer: "front",
    box: (level) => [-46, -44, 46, 16 + Math.max(0, level)],
    draw: () =>
        `<path class="mascot-line-shade" stroke-width="5" d="M-30 -8L0 -34L30 -8"/><circle class="mascot-warm" cy="-35" r="9"/><path data-part="sheet" class="mascot-paper"/><path data-part="text" class="mascot-line-main" stroke-width="8"/><g data-part="end"><rect class="mascot-tan" x="-38" y="-9" width="76" height="20" rx="9"/></g><rect class="mascot-tan" x="-38" y="-12" width="76" height="22" rx="10"/><rect class="mascot-shade" x="-46" y="-8" width="11" height="14" rx="5"/><rect class="mascot-shade" x="35" y="-8" width="11" height="14" rx="5"/>`,
    level: (node, value) => {
        const length = Math.max(0, value);
        part(node, "sheet")?.setAttribute("d", `M-30 0H30V${length.toFixed(1)}H-30Z`);
        part(node, "end")?.setAttribute("transform", `translate(0 ${length.toFixed(1)})`);
        let lines = "";
        for (let y = 24, index = 0; y < length - 16; y += 19, index += 1) lines += `M-17 ${y}H${index % 3 === 2 ? 3 : 17}`;
        part(node, "text")?.setAttribute("d", lines);
    },
});

const SNAP = 5000;

export const readingScroll = defineClip({
    id: "reading.scroll",
    still: 2600,
    state: "reading",
    weight: "common",
    duration: 6900,
    faces: [
        [60, "notice", 200],
        [1100, "read", 220],
        [4000, "doubt", 200],
        [SNAP + 40, "notice", 90],
        [5550, "sheepish", 220],
        [6350, "hi", 280],
    ],
    gaze: [
        [60, 16, -15, 180],
        [820, 17, 9, 260],
        [1250, 11, -15, 200],
        [1500, 21, -15, 180],
        [1720, 11, -8, 150],
        [1950, 21, -8, 180],
        [2170, 11, 0, 150],
        [2400, 21, 0, 180],
        [2620, 11, 7, 150],
        [2850, 21, 8, 180],
        [3080, 11, 14, 150],
        [3320, 21, 15, 180],
        [3900, 15, 17, 200],
        [SNAP + 40, 16, -13, 110],
        [5600, 0, 0, 220],
    ],
    blinks: [1220, 3650, 5580],
    autoBlink: false,
    move: {
        k: step(100, 1, 0.78, 5750),
        x: [
            [100, 0],
            [560, -56, "soft"],
            [3300, -56],
            [4000, -48, "soft"],
            [SNAP, -48],
            [SNAP + 200, -64, "enter"],
            [5700, -56, "soft"],
            [5750, -56],
            [6230, 0, "soft"],
        ],
        rot: [
            [600, 0],
            [1100, -4, "soft"],
            [3300, 8, "sway"],
            [4000, 17, "soft"],
            [SNAP, 18],
            [SNAP + 170, -9, "enter"],
            [5700, 0, "settle"],
        ],
        y: [[SNAP + 20, 0], [SNAP + 170, -22, "rise"], [SNAP + 330, 0, "fall"]],
        sy: [
            [300, 1],
            [900, 1.1, "soft"],
            [1200, 1.1],
            [3300, 0.93, "sway"],
            [4000, 0.82, "soft"],
            [SNAP, 0.81],
            [SNAP + 150, 1.14, "enter"],
            [SNAP + 320, 1.03, "soft"],
            [SNAP + 390, 0.86, "enter"],
            [5900, 1, "settle"],
        ],
    },
    props: [
        {
            id: "scroll",
            kind: "scroll",
            move: {
                x: [[240, 100], [6100, 100]],
                y: [
                    [240, -112],
                    [640, -84, "enter"],
                    [5560, -84],
                    [5680, -96, "rise"],
                    [5960, -20, "fall"],
                ],
                rot: [[240, 0], [480, -9, "soft"], [700, 5, "sway"], [900, 0, "sway"], [SNAP + 60, 0], [SNAP + 190, 11, "enter"], [SNAP + 340, -7, "sway"], [5500, 0, "settle"], [5680, 0], [5960, 40, "soft"]],
                k: [[240, 0], [560, 1, "enter"], [5680, 1], [5960, 0, "exit"]],
                level: [
                    [760, 4],
                    [1060, 150, "fall"],
                    [1170, 138, "rise"],
                    [1280, 150, "fall"],
                    [SNAP - 20, 150],
                    [SNAP + 170, 4, "exit"],
                ],
            },
        },
    ],
});

export default [readingGlasses, readingBook, readingScroll];
