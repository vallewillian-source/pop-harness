import type { Clip, MascotState, MascotTopic } from "./clip";
import { VariantPicker } from "./picker";
import type { SeenStore } from "./seen";

export const MIN_SWAP_MS = 1000;
export const SWAP_HOLD_MS = MIN_SWAP_MS + 20;
export const ACT_GAP_MS: readonly [number, number] = [8000, 20000];
export const REMIND_GAP_MS: readonly [number, number] = [14000, 26000];
export const PATIENCE_MS = 12000;
export const SLEEP_AFTER_MS = 4 * 60 * 1000;
const DWELL_MS: readonly [number, number] = [9000, 17000];
const SEEN_AFTER_MS = 1200;

export const MOMENTS: ReadonlySet<MascotState> = new Set(["done", "declined", "error", "hello", "noticed", "nudge", "waking"]);
const REMINDERS: ReadonlySet<MascotState> = new Set(["approval", "offline"]);
const CALM: ReadonlySet<MascotState> = new Set(["idle", "listening", "asleep", "approval"]);
const PATIENT: ReadonlySet<MascotState> = new Set(["thinking", "using"]);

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
    topic: MascotTopic | null = null;
    private wanted: MascotState = "idle";
    private moment: MascotState | null = null;
    private now = 0;
    private lastSwap = -Infinity;
    private since = 0;
    private stirred = 0;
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
        const target = this.target();
        return target === this.state ? null : target;
    }

    request(state: MascotState): void {
        this.stir();
        if (MOMENTS.has(state)) {
            if ((state !== "nudge" && state !== "noticed") || this.wanted === "idle") this.moment = state;
            return;
        }
        this.wanted = state;
        if (!CALM.has(state)) this.moment = null;
    }

    stir(): void {
        this.stirred = this.now;
    }

    advance(elapsed: number): number {
        this.now += elapsed;
        const { stage } = this.options;
        if (stage.clip === null) {
            this.enter(this.target());
            return this.wait();
        }
        if (!this.marked && stage.time >= SEEN_AFTER_MS) {
            this.marked = true;
            this.options.seen.mark(stage.clip.id);
        }
        if (this.now - this.lastSwap < SWAP_HOLD_MS) return this.wait();

        const target = this.target();
        if (target !== this.state) {
            this.enter(target);
            return this.wait();
        }
        if (stage.ended) {
            if (this.state === "asleep") return this.wait();
            if (REMINDERS.has(this.state) && stage.clip.role !== "base") {
                const base = this.base();
                if (base !== null) this.begin(base);
                return this.wait();
            }
            this.begin(this.opening(this.state));
            return this.wait();
        }
        if (stage.clip.role === "base") {
            if (this.now >= this.nextAct) {
                const acts = this.options.clips(this.state).filter((clip) => clip.role === "act");
                if (acts.length > 0) this.begin(this.picker.pick(this.state, acts));
                else this.nextAct = Infinity;
            }
        } else if (stage.looping && this.now >= this.leaveAt) {
            this.leaveAt = Infinity;
            stage.finish();
        }
        return this.wait();
    }

    private target(): MascotState {
        const { stage } = this.options;
        const moment = this.moment !== null && this.moment !== this.state && this.has(this.moment) ? this.moment : null;
        const next = moment ?? (this.wanted === "idle" && this.drowsy() ? "asleep" : this.wanted);
        if (this.state === "asleep") return next !== "asleep" && this.has("waking") ? "waking" : next;
        const playing = MOMENTS.has(this.state) && stage.clip !== null && !stage.ended;
        if (playing && this.state === "waking" && CALM.has(this.wanted)) return this.state;
        if (moment === null && playing && CALM.has(this.wanted)) return this.state;
        return next;
    }

    private drowsy(): boolean {
        return this.has("asleep") && this.now - this.stirred >= SLEEP_AFTER_MS;
    }

    private has(state: MascotState): boolean {
        return this.options.clips(state).length > 0;
    }

    private enter(state: MascotState): void {
        const clip = this.opening(state);
        if (clip === null) return;
        this.state = state;
        this.since = this.now;
        if (this.moment === state) this.moment = null;
        this.begin(clip);
    }

    private base(): Clip | null {
        return this.options.clips("idle").find((clip) => clip.role === "base") ?? null;
    }

    private opening(state: MascotState): Clip | null {
        if (state === "idle") return this.base();
        const fits = (clip: Clip) => clip.topic === null || clip.topic === this.topic;
        const own = this.options.clips(state).filter(fits);
        if (PATIENT.has(state)) {
            const long = this.now - this.since >= PATIENCE_MS && this.state === state;
            const resting = this.options.stage.clip?.state === "patience";
            const patient = long && !resting ? this.options.clips("patience") : [];
            if (patient.length > 0) return this.picker.pick("patience", patient);
            if (state === "thinking" && this.topic !== null) {
                own.push(...this.options.clips("using").filter((clip) => clip.topic === this.topic));
            }
        }
        return own.length === 0 ? null : this.picker.pick(state, own);
    }

    private begin(clip: Clip | null): void {
        if (clip === null) return;
        this.lastSwap = this.now;
        this.marked = clip.role === "base";
        const span = (range: readonly [number, number]) => range[0] + this.random() * (range[1] - range[0]);
        const gap = REMINDERS.has(this.state) ? REMIND_GAP_MS : ACT_GAP_MS;
        this.nextAct = clip.role === "base" ? this.now + span(gap) : Infinity;
        const rotates = clip.loop !== null && clip.role !== "base" && this.rotates();
        this.leaveAt = rotates ? this.now + span(DWELL_MS) : Infinity;
        this.options.stage.play(clip);
        this.options.onSwap?.(clip, this.now);
    }

    private rotates(): boolean {
        if (REMINDERS.has(this.state)) return true;
        const choices = this.options.clips(this.state).length;
        return choices + (PATIENT.has(this.state) ? this.options.clips("patience").length : 0) > 1;
    }

    private wait(): number {
        const { stage } = this.options;
        const unlock = Math.max(0, this.lastSwap + SWAP_HOLD_MS - this.now);
        const target = this.target();
        if (target !== this.state) return this.has(target) ? unlock : Infinity;
        if (stage.ended) return this.state === "asleep" ? Infinity : unlock;
        let need = Math.min(this.nextAct, stage.looping ? this.leaveAt : Infinity) - this.now;
        if (!this.marked) need = Math.min(need, Math.max(0, SEEN_AFTER_MS - stage.time));
        if (this.state === "idle" && this.wanted === "idle" && this.has("asleep")) {
            need = Math.min(need, this.stirred + SLEEP_AFTER_MS - this.now);
        }
        return Math.max(0, need);
    }
}
