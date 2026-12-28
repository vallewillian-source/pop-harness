import { cuesAt, DATE_CUES } from "./almanac";
import type { Clip, Cue, MascotState, MascotTopic } from "./clip";
import { createSheet, Painter } from "./canvas";
import { MascotClock, type ClockClient } from "./clock";
import { ClipLibrary } from "./clips";
import { Director, MOMENTS, SWAP_HOLD_MS } from "./director";
import { Player } from "./player";
import { Rig } from "./rig";
import { createSeenStore, type SeenStore } from "./seen";

export type MascotHandle = {
    request: (state: MascotState, cue?: Cue | null) => void;
    cues: (cues: readonly Cue[]) => void;
    topic: (topic: MascotTopic | null) => void;
    look: (target: { x: number; y: number } | null) => void;
    press: (side: number) => void;
    stir: () => void;
    run: (active: boolean) => void;
    destroy: () => void;
};

export type MountOptions = {
    size: number;
    state: MascotState;
    topic?: MascotTopic | null;
    greet?: boolean;
    reduced?: boolean;
    clock?: MascotClock;
    library?: ClipLibrary;
    seen?: SeenStore;
    now?: () => Date;
    locale?: string;
    random?: () => number;
    onSwap?: (clip: Clip) => void;
};

const POKE_GAP_MS = 1600;
const DIZZY_POKES = 3;
const SULK_POKES = 10;

const sharedClock = new MascotClock();
const sharedLibrary = new ClipLibrary();
let sharedSeen: SeenStore | null = null;

export async function mountMascot(canvas: HTMLCanvasElement, options: MountOptions): Promise<MascotHandle> {
    const clock = options.clock ?? sharedClock;
    const library = options.library ?? sharedLibrary;
    const seen = options.seen ?? (sharedSeen ??= createSeenStore());
    const reduced = options.reduced === true;
    const greets = options.greet === true && !reduced;
    await Promise.all([library.load("idle"), ...(greets ? [library.load("hello")] : [])]);

    const sheet = createSheet();
    const painter = new Painter(canvas, sheet, options.size, () => painter.paint());
    const player = new Player(new Rig(sheet, options.size), {
        random: options.random,
        breathes: !reduced,
    });
    const now = options.now ?? (() => new Date());
    const calendar = () => cuesAt(now(), options.locale ?? document.documentElement.lang);
    const director = new Director({
        stage: player,
        clips: (state) => library.get(state),
        seen,
        cues: calendar,
        random: options.random,
        onSwap: options.onSwap,
    });

    let wanted = options.state;
    let shown: MascotState | null = null;
    let sinceStill = Infinity;
    let alive = true;
    let pokes = 0;
    let poked = -Infinity;

    const still: ClockClient = {
        advance: (elapsed) => {
            sinceStill += elapsed;
            if (wanted === shown) return Infinity;
            if (sinceStill < SWAP_HOLD_MS) return SWAP_HOLD_MS - sinceStill;
            const clip = library.get(wanted).find((entry) => entry.topic === null || entry.topic === director.topic);
            if (clip === undefined) return Infinity;
            shown = wanted;
            sinceStill = 0;
            player.rest(clip, clip.source.still ?? 0);
            painter.paint();
            options.onSwap?.(clip);
            return Infinity;
        },
    };
    const live: ClockClient = {
        advance: (elapsed) => {
            const need = player.advance(elapsed);
            painter.paint();
            const before = player.clip;
            const decision = director.advance(elapsed);
            return player.clip === before ? Math.min(need, decision) : 0;
        },
    };
    const client = reduced ? still : live;

    const wake = () => {
        if (alive) clock.wake(client);
    };
    const request = (state: MascotState, cue: Cue | null = null) => {
        if (!MOMENTS.has(state)) wanted = state;
        director.request(state, cue);
        void library.load(state).then(wake);
        if (state === "idle" && !reduced && calendar().some((entry) => DATE_CUES.has(entry))) void library.dates().then(wake);
    };
    const topic = (next: MascotTopic | null) => {
        director.topic = next;
        if (next !== null) void library.load("using").then(wake);
    };
    topic(options.topic ?? null);
    request(options.state);
    if (greets) {
        player.hide();
        director.request("hello");
    }
    painter.paint();

    return {
        request,
        cues: (cues) => {
            director.cues = cues;
        },
        topic,
        look: (target) => {
            if (reduced) return;
            player.look(target);
            wake();
        },
        press: (side) => {
            if (reduced) return;
            player.press(side);
            const time = performance.now();
            pokes = time - poked < POKE_GAP_MS ? pokes + 1 : 1;
            poked = time;
            if (pokes < DIZZY_POKES) request("nudge");
            else if (pokes === DIZZY_POKES) request("dizzy");
            else if (pokes === SULK_POKES) request("sulk");
            wake();
        },
        stir: () => {
            director.stir();
            wake();
        },
        run: (active) => {
            if (active && alive) clock.add(client);
            else clock.remove(client);
        },
        destroy: () => {
            alive = false;
            clock.remove(client);
            player.destroy();
            painter.destroy();
        },
    };
}

export function warmMascot(library: ClipLibrary = sharedLibrary): Promise<void> {
    return library.warm();
}
