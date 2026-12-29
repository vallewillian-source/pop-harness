import { DATE_CUES, HOUR_CUES } from "./almanac";
import type { Clip, Cue, MascotState, MascotTopic } from "./clip";
import { VariantPicker } from "./picker";
import type { SeenStore } from "./seen";

export const MIN_SWAP_MS = 1000;
export const SWAP_HOLD_MS = MIN_SWAP_MS + 20;
export const ACT_GAP_MS: readonly [number, number] = [8000, 20000];
const REMIND_GAP_MS: readonly [number, number] = [14000, 26000];
export const PATIENCE_MS = 12000;
export const SLEEP_AFTER_MS = 4 * 60 * 1000;
export const SECOND_CALL_MS = 20000;
const DATE_GAP_MS = 3 * 60 * 1000;
const HOUR_GAP_MS = 12 * 60 * 1000;
const PODIUM_GAP_DAYS = 3;
const GENERAL_TOPIC: MascotTopic = "settings";
const AMBIENT_CHANCE = 0.4;
const DWELL_MS: readonly [number, number] = [9000, 17000];
const REMIND_DWELL_MS: readonly [number, number] = [5000, 8000];
const SEEN_AFTER_MS = 1200;

export const MOMENTS: ReadonlySet<MascotState> = new Set(["done", "declined", "error", "hello", "noticed", "nudge", "waking", "erased", "online", "dizzy", "sulk"]);
const GENTLE: ReadonlySet<MascotState> = new Set(["noticed", "nudge", "dizzy", "sulk"]);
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
    cues?: () => readonly Cue[];
    random?: () => number;
    onSwap?: (clip: Clip, now: number) => void;
};

export class Director {
    state: MascotState = "idle";
    topic: MascotTopic | null = null;
    cues: readonly Cue[] = [];
    private wanted: MascotState = "idle";
    private moment: MascotState | null = null;
    private momentCue: Cue | null = null;
    private called = false;
    private ambientAt: { [K in "date" | "hour"]: number } = { date: -Infinity, hour: -Infinity };
    private now = 0;
    private lastSwap = -Infinity;
    private since = 0;
    private stirred = 0;
    private nextAct = Infinity;
    private leaveAt = Infinity;
    private marked = false;
    private last: string | null = null;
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

    request(state: MascotState, cue: Cue | null = null): void {
        this.stir();
        if (MOMENTS.has(state)) {
            const welcome = GENTLE.has(state) ? this.wanted === "idle" : state !== "erased" || CALM.has(this.wanted);
            if (!welcome) return;
            this.moment = state;
            this.momentCue = cue;
            return;
        }
        if (state !== "approval") this.called = false;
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
            const { id, weight, cue, state } = stage.clip;
            this.options.seen.mark(id, weight, cue === null && this.plain(state).length > 1);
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
            this.begin(this.favoured(this.state) ?? this.opening(this.state));
            return this.wait();
        }
        if (stage.clip.role === "base") {
            if (this.now >= this.nextAct) {
                const act = this.act();
                if (act !== null) this.begin(act);
                else this.nextAct = Infinity;
            }
        } else if (stage.looping && this.now >= this.leaveAt) {
            this.leaveAt = Infinity;
            stage.finish();
        }
        return this.wait();
    }

    private act(): Clip | null {
        if (this.state === "approval" && this.waiting()) {
            this.called = true;
            const call = this.cued("approval", ["waiting"])[0];
            if (call !== undefined) return this.picker.remember(call);
        }
        const ambient = this.state === "idle" ? this.ambient() : null;
        if (ambient !== null) return this.picker.remember(ambient);
        const favoured = this.favoured(this.state);
        if (favoured !== null) return favoured;
        const acts = this.plain(this.state).filter((clip) => clip.role === "act");
        return acts.length === 0 ? null : this.picker.pick(this.state, acts);
    }

    private waiting(): boolean {
        return !this.called && this.now - this.since >= SECOND_CALL_MS && this.cued("approval", ["waiting"]).length > 0;
    }

    private plain(state: MascotState): Clip[] {
        return this.options.clips(state).filter((clip) => clip.cue === null);
    }

    private cued(state: MascotState, cues: readonly Cue[]): Clip[] {
        return this.options.clips(state).filter((clip) => clip.cue !== null && cues.includes(clip.cue));
    }

    private ambient(): Clip | null {
        const cues = this.options.cues?.() ?? [];
        const kinds = [
            ["date", DATE_CUES, DATE_GAP_MS],
            ["hour", HOUR_CUES, HOUR_GAP_MS],
        ] as const;
        for (const [kind, set, gap] of kinds) {
            const [clip] = this.cued(
                "idle",
                cues.filter((cue) => set.has(cue)),
            );
            if (clip === undefined || this.now - this.ambientAt[kind] < gap || this.random() >= AMBIENT_CHANCE) continue;
            this.ambientAt[kind] = this.now;
            return clip;
        }
        return null;
    }

    private favoured(state: MascotState): Clip | null {
        const cues = state === "done" && this.momentCue !== null ? [this.momentCue] : this.cues;
        const [clip] = this.cued(state, cues);
        if (clip === undefined || clip.id === this.last) return null;
        if (clip.weight === "rare" && !this.options.seen.rested(clip.id, PODIUM_GAP_DAYS)) return null;
        return this.picker.remember(clip);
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
        const clip = this.favoured(state) ?? this.opening(state);
        if (clip === null) return;
        this.state = state;
        this.since = this.now;
        this.last = null;
        if (this.moment === state) {
            this.moment = null;
            this.momentCue = null;
        }
        this.begin(clip);
    }

    private base(): Clip | null {
        return this.options.clips("idle").find((clip) => clip.role === "base") ?? null;
    }

    private opening(state: MascotState): Clip | null {
        if (state === "idle") return this.base();
        const topic = this.topic ?? GENERAL_TOPIC;
        const fits = (clip: Clip) => clip.topic === null || clip.topic === topic;
        const own = this.plain(state).filter(fits);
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
        if (clip.role !== "base") this.last = clip.id;
        this.marked = clip.role === "base";
        const span = (range: readonly [number, number]) => range[0] + this.random() * (range[1] - range[0]);
        const gap = REMINDERS.has(this.state) ? REMIND_GAP_MS : ACT_GAP_MS;
        const calls = this.state === "approval" && !this.called && this.cued("approval", ["waiting"]).length > 0;
        const call = calls ? Math.max(this.now + SWAP_HOLD_MS, this.since + SECOND_CALL_MS) : Infinity;
        this.nextAct = clip.role === "base" ? Math.min(call, this.now + span(gap)) : Infinity;
        const rotates = clip.loop !== null && clip.role !== "base" && this.rotates();
        this.leaveAt = rotates ? this.now + span(REMINDERS.has(this.state) ? REMIND_DWELL_MS : DWELL_MS) : Infinity;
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
