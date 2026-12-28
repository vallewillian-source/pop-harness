import type { Clip, MascotState } from "./clip";
import { VariantPicker } from "./picker";
import type { SeenStore } from "./seen";

export const MIN_SWAP_MS = 1000;
export const SWAP_HOLD_MS = MIN_SWAP_MS + 20;
export const ACT_GAP_MS: readonly [number, number] = [8000, 20000];
const DWELL_MS: readonly [number, number] = [9000, 17000];
const SEEN_AFTER_MS = 1200;

const MOMENTS = new Set<MascotState>(["done", "error"]);

export type Stage = {
    readonly clip: Clip | null;
    readonly time: number;
    readonly ended: boolean;
    readonly looping: boolean;
    play: (clip: Clip) => void;
    finish: () => void;
};

export type DirectorOptions = {
    stage: Stage;
    clips: (state: MascotState) => readonly Clip[];
    seen: SeenStore;
    random?: () => number;
    onSwap?: (clip: Clip, now: number) => void;
};

export class Director {
    state: MascotState = "idle";
    private wanted: MascotState = "idle";
    private now = 0;
    private lastSwap = -Infinity;
    private nextAct = Infinity;
    private leaveAt = Infinity;
    private marked = false;
    private readonly random: () => number;
    private readonly picker: VariantPicker;

    constructor(private readonly options: DirectorOptions) {
        this.random = options.random ?? Math.random;
        this.picker = new VariantPicker(options.seen, this.random);
    }

    get pending(): MascotState | null {
        return this.wanted === this.state ? null : this.wanted;
    }

    request(state: MascotState): void {
        if (state === "idle" && MOMENTS.has(this.wanted)) return;
        this.wanted = state;
    }

    advance(elapsed: number): number {
        this.now += elapsed;
        const { stage } = this.options;
        if (stage.clip === null) {
            this.state = this.wanted;
            this.begin(this.opening(this.state));
            return this.wait();
        }
        if (!this.marked && stage.time >= SEEN_AFTER_MS) {
            this.marked = true;
            this.options.seen.mark(stage.clip.id);
        }
        if (this.now - this.lastSwap < SWAP_HOLD_MS) return this.wait();

        if (this.wanted !== this.state) {
            const clip = this.opening(this.wanted);
            if (clip !== null) {
                this.state = this.wanted;
                this.begin(clip);
            }
            return this.wait();
        }
        if (stage.ended) {
            if (MOMENTS.has(this.state)) {
                this.state = "idle";
                this.wanted = "idle";
            }
            this.begin(this.opening(this.state));
            return this.wait();
        }
        if (this.state === "idle") {
            if (stage.clip.role === "base" && this.now >= this.nextAct) {
                const acts = this.options.clips("idle").filter((clip) => clip.role === "act");
                if (acts.length > 0) this.begin(this.picker.pick("idle", acts));
                else this.nextAct = Infinity;
            }
        } else if (stage.looping && this.now >= this.leaveAt) {
            this.leaveAt = Infinity;
            stage.finish();
        }
        return this.wait();
    }

    private opening(state: MascotState): Clip | null {
        const clips = this.options.clips(state);
        if (clips.length === 0) return null;
        if (state === "idle") return clips.find((clip) => clip.role === "base") ?? null;
        return this.picker.pick(state, clips);
    }

    private begin(clip: Clip | null): void {
        if (clip === null) return;
        this.lastSwap = this.now;
        this.marked = clip.role === "base";
        const span = (range: readonly [number, number]) => range[0] + this.random() * (range[1] - range[0]);
        this.nextAct = clip.role === "base" ? this.now + span(ACT_GAP_MS) : Infinity;
        const rotates = clip.state !== "idle" && clip.loop !== null && this.options.clips(clip.state).length > 1;
        this.leaveAt = rotates ? this.now + span(DWELL_MS) : Infinity;
        this.options.stage.play(clip);
        this.options.onSwap?.(clip, this.now);
    }

    private wait(): number {
        const { stage } = this.options;
        const unlock = Math.max(0, this.lastSwap + SWAP_HOLD_MS - this.now);
        if (this.wanted !== this.state && this.options.clips(this.wanted).length === 0) return Infinity;
        if (this.wanted !== this.state || stage.ended) return unlock;
        let need = Math.min(this.nextAct, stage.looping ? this.leaveAt : Infinity) - this.now;
        if (!this.marked) need = Math.min(need, Math.max(0, SEEN_AFTER_MS - stage.time));
        return Math.max(0, need);
    }
}
