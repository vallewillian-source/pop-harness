import type { Clip, MascotState } from "./clip";
import { MascotClock, type ClockClient } from "./clock";
import { ClipLibrary } from "./clips";
import { Director, SWAP_HOLD_MS } from "./director";
import { Player } from "./player";
import { Rig } from "./rig";
import { createSeenStore, type SeenStore } from "./seen";

export type MascotHandle = {
    request: (state: MascotState) => void;
    run: (active: boolean) => void;
    destroy: () => void;
};

export type MountOptions = {
    size: number;
    state: MascotState;
    reduced?: boolean;
    clock?: MascotClock;
    library?: ClipLibrary;
    seen?: SeenStore;
    random?: () => number;
    onSwap?: (clip: Clip) => void;
};

const sharedClock = new MascotClock();
const sharedLibrary = new ClipLibrary();
let sharedSeen: SeenStore | null = null;

export async function mountMascot(svg: SVGSVGElement, options: MountOptions): Promise<MascotHandle> {
    const clock = options.clock ?? sharedClock;
    const library = options.library ?? sharedLibrary;
    const seen = options.seen ?? (sharedSeen ??= createSeenStore());
    await library.load("idle");

    svg.replaceChildren();
    const player = new Player(new Rig(svg, options.size), {
        random: options.random,
        breathes: options.reduced !== true,
    });
    const director = new Director({
        stage: player,
        clips: (state) => library.get(state),
        seen,
        random: options.random,
        onSwap: options.onSwap,
    });

    let wanted = options.state;
    let shown: MascotState | null = null;
    let sinceStill = Infinity;
    let alive = true;

    const still: ClockClient = {
        advance: (elapsed) => {
            sinceStill += elapsed;
            if (wanted === shown) return Infinity;
            if (sinceStill < SWAP_HOLD_MS) return SWAP_HOLD_MS - sinceStill;
            const clip = library.get(wanted)[0];
            if (clip === undefined) return Infinity;
            shown = wanted;
            sinceStill = 0;
            player.rest(clip, clip.source.still ?? 0);
            options.onSwap?.(clip);
            return Infinity;
        },
    };
    const live: ClockClient = {
        advance: (elapsed) => {
            const need = player.advance(elapsed);
            const before = player.clip;
            const decision = director.advance(elapsed);
            return player.clip === before ? Math.min(need, decision) : 0;
        },
    };
    const client = options.reduced === true ? still : live;

    const request = (state: MascotState) => {
        wanted = state;
        director.request(state);
        void library.load(state).then(() => {
            if (alive) clock.wake(client);
        });
    };
    request(options.state);

    return {
        request,
        run: (active) => {
            if (active && alive) clock.add(client);
            else clock.remove(client);
        },
        destroy: () => {
            alive = false;
            clock.remove(client);
            player.destroy();
        },
    };
}
