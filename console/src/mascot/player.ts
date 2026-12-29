import { BLINK_MS, PROP_CHANNELS, sampleProp, type Clip, type CompiledProp } from "./clip";
import { clamp, mix } from "./ease";
import { EYE } from "./geometry";
import { C, CHANNELS, restPose, type PoseBuffer } from "./pose";
import { propBox } from "./props";
import type { PropView, Rig } from "./rig";

const COUNT = CHANNELS.length;
const PROP_COUNT = PROP_CHANNELS.length;
const SUBSTEP = 1 / 240;
const INERTIA_MS = 720;
const LEAVE_MS = 400;
const FADE_MS = 170;
const GRAVITY = 0.0019;
const BREATH_MS = 3700;
const BREATH_SPAN = 2900;
const BREATHS = 2;
const BREATH_REST_MS = 10000;
const BREATH_ROUND = BREATHS * BREATH_MS + BREATH_REST_MS;
const BREATH_TRAVEL = 0.0035;
const BREATH_PIXELS = 0.2;
const SLACK_PIXELS = 0.12;
const SLOW_FRAME_MS = 1000 / 30;
const FAST_PIXELS = 0.09;
const CREEP_FRAME_MS = 1000 / 20;
const CREEP_PIXELS = 0.012;
const START_SLACK_MS = 4;

const LOOK_REACH = { x: 17, y: 13 } as const;
const LOOK_WEIGHT = 0.85;
const PRESS_SPEED = 4.2;

const HALF_LIFE = CHANNELS.map((_, slot) => {
    if (slot === C.dx || slot === C.dy) return 26;
    if (slot >= C.open) return 18;
    return 15;
});

type Spring = { value: number; speed: number };

function springStep(spring: Spring, target: number, hz: number, damping: number, dt: number): void {
    const omega = hz * 2 * Math.PI;
    spring.speed += (omega * omega * (target - spring.value) - 2 * damping * omega * spring.speed) * dt;
    spring.value += spring.speed * dt;
}

type LiveProp = {
    spec: CompiledProp;
    view: PropView;
    now: Float64Array;
    before: Float64Array;
    offset: Float64Array;
    speed: Float64Array;
    anchorX: Spring;
    anchorY: Spring;
    anchorRot: Spring;
    fresh: boolean;
    leaving: number;
};

export type PlayerOptions = {
    random?: () => number;
    breathes?: boolean;
};

export class Player {
    clip: Clip | null = null;
    time = 0;
    ended = false;
    readonly pose: PoseBuffer = restPose();
    private readonly random: () => number;
    private readonly breathes: boolean;
    private readonly breathStep: number;
    private readonly slack: number;
    private readonly raw: PoseBuffer = restPose();
    private readonly beforeRaw: PoseBuffer = restPose();
    private readonly speed = new Float64Array(COUNT);
    private readonly offset = new Float64Array(COUNT);
    private readonly drift = new Float64Array(COUNT);
    private readonly scratch = new Float64Array(COUNT);
    private readonly shift = new Float64Array(4);
    private readonly lead = { x: 0, y: 0 };
    private readonly faceX: Spring = { value: 0, speed: 0 };
    private readonly faceY: Spring = { value: 0, speed: 0 };
    private readonly tail: Spring = { value: 0, speed: 0 };
    private readonly pull: Spring = { value: 1, speed: 0 };
    private readonly lookX: Spring = { value: 0, speed: 0 };
    private readonly lookY: Spring = { value: 0, speed: 0 };
    private readonly lookAmount: Spring = { value: 0, speed: 0 };
    private readonly dent: Spring = { value: 0, speed: 0 };
    private lookGoal: { x: number; y: number } | null = null;
    private dentSide = 0;
    spill = { amount: 0, prop: "", at: 0 };
    private props: LiveProp[] = [];
    private sinceSwap = Infinity;
    private finishing = false;
    private clock = 0;
    private blinkAt = 1400;
    private blinkStart = -Infinity;
    private glanceAt = 2600;
    private glanceBack = Infinity;
    private lastPace = 0;
    private glance = { x: 0, y: 0, fromX: 0, fromY: 0, start: -Infinity };

    constructor(
        readonly rig: Rig,
        options: PlayerOptions = {},
    ) {
        this.random = options.random ?? Math.random;
        this.breathes = options.breathes ?? true;
        this.slack = clamp(SLACK_PIXELS / rig.pixels, 0.5, 1.2);
        this.breathStep = clamp(BREATH_PIXELS / (BREATH_TRAVEL * rig.pixels), 50, 280);
        this.render(0);
    }

    get looping(): boolean {
        return this.clip?.loop != null && !this.finishing;
    }

    play(clip: Clip): void {
        this.clip = clip;
        this.time = 0;
        this.ended = false;
        this.finishing = false;
        clip.sample(0, this.scratch);
        for (let slot = 0; slot < COUNT; slot += 1) {
            this.offset[slot] = (this.raw[slot] as number) - (this.scratch[slot] as number);
            this.drift[slot] = clamp(this.speed[slot] as number, -0.9, 0.9);
        }
        this.sinceSwap = 0;
        const start = new Float64Array(PROP_COUNT);
        const kept: LiveProp[] = [];
        const reused = new Set<LiveProp>();
        for (const spec of clip.props) {
            const twin = this.props.find(
                (prop) =>
                    prop.leaving < 0 &&
                    prop.spec.id === spec.id &&
                    prop.spec.kind === spec.kind &&
                    prop.spec.anchor === spec.anchor &&
                    (prop.now[5] as number) * (prop.now[3] as number) > 0.02,
            );
            if (twin !== undefined) {
                sampleProp(spec, 0, start);
                for (let slot = 0; slot < PROP_COUNT; slot += 1) {
                    twin.offset[slot] = (twin.now[slot] as number) - (start[slot] as number);
                }
                twin.spec = spec;
                reused.add(twin);
                kept.push(twin);
            } else {
                kept.push(this.mount(spec));
            }
        }
        for (const prop of this.props) {
            if (reused.has(prop)) continue;
            if (prop.leaving >= 0) {
                kept.push(prop);
            } else if ((prop.now[5] as number) * (prop.now[3] as number) > 0.02) {
                this.release(prop);
                kept.push(prop);
            } else {
                prop.view.remove();
            }
        }
        this.props = kept;
    }

    hide(): void {
        this.raw[C.k] = 0.02;
        this.render(0);
    }

    look(target: { x: number; y: number } | null): void {
        this.lookGoal =
            target === null
                ? null
                : { x: clamp(target.x, -1, 1) * LOOK_REACH.x, y: clamp(target.y, -1, 1) * LOOK_REACH.y };
        if (this.lookGoal !== null && this.lookAmount.value < 0.02) {
            this.snap(this.lookX, this.lookGoal.x);
            this.snap(this.lookY, this.lookGoal.y);
        }
    }

    press(side: number): void {
        this.dentSide = clamp(side, -1, 1);
        this.dent.speed = -PRESS_SPEED;
    }

    finish(): void {
        if (this.clip?.loop != null) this.finishing = true;
    }

    rest(clip: Clip, at: number): void {
        this.play(clip);
        this.time = at;
        this.offset.fill(0);
        this.drift.fill(0);
        this.sinceSwap = Infinity;
        for (const prop of [...this.props]) {
            if (prop.leaving >= 0) prop.view.remove();
        }
        this.props = this.props.filter((prop) => prop.leaving < 0);
        clip.sample(at, this.raw);
        this.beforeRaw.set(this.raw);
        this.speed.fill(0);
        this.faceX.value = this.raw[C.dx] as number;
        this.faceY.value = this.raw[C.dy] as number;
        this.tail.value = 0;
        this.pull.value = 1;
        this.render(0);
    }

    advance(elapsed: number): number {
        const clip = this.clip;
        if (clip === null) return Infinity;
        this.clock += elapsed;
        this.time += elapsed;
        this.sinceSwap += elapsed;
        if (clip.loop !== null && !this.finishing) {
            const [from, to] = clip.loop;
            while (this.time >= to) this.time -= to - from;
        }
        if (this.time >= clip.duration) {
            this.time = clip.duration;
            this.ended = true;
        }
        this.scheduleLife(clip);
        return this.render(elapsed);
    }

    destroy(): void {
        for (const prop of this.props) prop.view.remove();
        this.props = [];
        this.rig.destroy();
    }

    private release(prop: LiveProp): void {
        const [x, y] = [prop.now[0] as number, prop.now[1] as number];
        const onFace = prop.spec.anchor === "face";
        const side = Math.abs(x) < 14 ? (onFace ? 0.35 : 1.15) : Math.sign(x);
        prop.leaving = 0;
        prop.offset[3] = prop.now[3] as number;
        prop.speed[0] = clamp(prop.speed[0] as number, -0.15, 0.15) + side * (onFace ? 0.36 : 0.2);
        prop.speed[1] = clamp(prop.speed[1] as number, -0.15, 0.1) - (onFace ? 0.62 : y > 60 ? 0.2 : 0.42);
        prop.speed[2] = side * 0.22;
    }

    private mount(spec: CompiledProp): LiveProp {
        const live: LiveProp = {
            spec,
            view: this.rig.prop(spec.kind),
            now: new Float64Array(PROP_COUNT),
            before: new Float64Array(PROP_COUNT),
            offset: new Float64Array(PROP_COUNT),
            speed: new Float64Array(PROP_COUNT),
            anchorX: { value: 0, speed: 0 },
            anchorY: { value: 0, speed: 0 },
            anchorRot: { value: 0, speed: 0 },
            fresh: true,
            leaving: -1,
        };
        sampleProp(spec, 0, live.now);
        live.view.place(0, 0, 0, 0, 1, 0, 0);
        return live;
    }

    private scheduleLife(clip: Clip): void {
        const now = this.clock;
        const closed = Math.abs(this.raw[C.arcL] as number) > 0.4 || (this.raw[C.open] as number) < 0.6;
        if (clip.source.autoBlink !== false && now >= this.blinkAt) {
            const near = clip.blinks.some((at) => Math.abs(at - this.time) < 700);
            if (!closed && !near) this.blinkStart = this.blinkAt;
            const double = !closed && this.random() < 0.16;
            this.blinkAt = now + (double ? 290 : 2300 + this.random() * 4200);
        }
        if (clip.source.glances === true) {
            if (now >= this.glanceBack) {
                this.moveGlance(0, 0, now);
                this.glanceBack = Infinity;
                this.glanceAt = now + 3200 + this.random() * 5600;
            } else if (now >= this.glanceAt && this.glanceBack === Infinity) {
                const side = this.random() < 0.5 ? -1 : 1;
                this.moveGlance(side * (5 + this.random() * 8), -4 + this.random() * 9, now);
                this.glanceBack = now + 700 + this.random() * 1500;
            }
        } else if (this.glance.x !== 0 || this.glance.y !== 0) {
            this.moveGlance(0, 0, now);
            this.glanceBack = Infinity;
            this.glanceAt = now + 2600;
        }
    }

    private moveGlance(x: number, y: number, now: number): void {
        const at = this.glanceNow();
        this.glance = { x, y, fromX: at.x, fromY: at.y, start: now };
    }

    private glanceNow(): { x: number; y: number } {
        const u = clamp((this.clock - this.glance.start) / 170);
        const eased = u * u * (3 - 2 * u);
        return {
            x: this.glance.fromX + (this.glance.x - this.glance.fromX) * eased,
            y: this.glance.fromY + (this.glance.y - this.glance.fromY) * eased,
        };
    }

    private blinkAmount(clip: Clip): number {
        const pulse = (since: number) =>
            since <= 0 || since >= BLINK_MS ? 0 : Math.sin(Math.PI * Math.pow(since / BLINK_MS, 0.8)) ** 1.4;
        let amount = pulse(this.clock - this.blinkStart);
        for (const at of clip.blinks) amount = Math.max(amount, pulse(this.time - at));
        return 1 - amount;
    }

    private render(elapsed: number): number {
        const clip = this.clip;
        const raw = this.raw;
        this.beforeRaw.set(raw);
        if (clip !== null) {
            clip.sample(this.time, raw);
            if (this.sinceSwap < INERTIA_MS) {
                const fade = clamp((INERTIA_MS - this.sinceSwap) / 200);
                for (let slot = 0; slot < COUNT; slot += 1) {
                    const from = this.offset[slot] as number;
                    const drift = this.drift[slot] as number;
                    if (from === 0 && drift === 0) continue;
                    const omega = (HALF_LIFE[slot] as number) / 1000;
                    const t = this.sinceSwap;
                    raw[slot] =
                        (raw[slot] as number) + (from + (drift + omega * from) * t) * Math.exp(-omega * t) * fade;
                }
            }
        }
        if (elapsed > 0 && elapsed <= 60) {
            for (let slot = 0; slot < COUNT; slot += 1) {
                this.speed[slot] = ((raw[slot] as number) - (this.beforeRaw[slot] as number)) / elapsed;
            }
        } else if (elapsed > 60) {
            this.speed.fill(0);
        }

        const pose = this.pose;
        pose.set(raw);
        const glance = this.glanceNow();
        const awake = Math.abs(raw[C.arcL] as number) < 0.5;
        const wish = this.lookGoal !== null && awake ? LOOK_WEIGHT : 0;
        const attention = this.lookAmount.value;
        const gazeX = mix((raw[C.dx] as number) + glance.x, this.lookX.value, attention);
        const gazeY = mix((raw[C.dy] as number) + glance.y, this.lookY.value, attention);
        const tailTarget =
            clamp(
                (this.speed[C.x] as number) * 48 -
                    (this.speed[C.y] as number) * 26 -
                    (this.speed[C.rot] as number) * 120 -
                    (this.speed[C.skew] as number) * 70,
                -17,
                17,
            ) + (raw[C.tail] as number);
        const vy = Math.abs(this.speed[C.y] as number) - Math.abs(this.speed[C.x] as number) * 0.55;
        const pullTarget = 1 + clamp(vy * 0.17, -0.05, 0.1);
        const span = Math.min(elapsed, 64) / 1000;
        const steps = Math.ceil(span / SUBSTEP);
        for (let step = 0; step < steps; step += 1) {
            const dt = span / steps;
            springStep(this.faceX, gazeX, 6.5, 1, dt);
            springStep(this.faceY, gazeY, 6.5, 1, dt);
            springStep(this.tail, tailTarget, 2.7, 0.3, dt);
            springStep(this.pull, pullTarget, 9, 1, dt);
            springStep(this.lookAmount, wish, 3.4, 1, dt);
            springStep(this.dent, 0, 3.1, 0.3, dt);
            if (this.lookGoal !== null) {
                springStep(this.lookX, this.lookGoal.x, 5, 1, dt);
                springStep(this.lookY, this.lookGoal.y, 5, 1, dt);
            }
        }
        if (elapsed > 64) {
            this.snap(this.faceX, gazeX);
            this.snap(this.faceY, gazeY);
            this.snap(this.tail, tailTarget);
            this.snap(this.pull, pullTarget);
            this.snap(this.lookAmount, wish);
            this.snap(this.dent, 0);
        }
        pose[C.dx] = this.faceX.value;
        pose[C.dy] = this.faceY.value;
        this.lead.x = clamp((gazeX - this.faceX.value) * 0.55, -7, 7);
        this.lead.y = clamp((gazeY - this.faceY.value) * 0.55, -6, 6);
        pose[C.tail] = this.tail.value;
        const phase = this.breathing() / BREATH_SPAN;
        const breath = this.breathes && clip?.source.breathes !== false && phase < 1 ? 0.019 * Math.sin(phase * Math.PI) ** 2 : 0;
        pose[C.sy] = (raw[C.sy] as number) * this.pull.value * (1 + breath) * (1 + this.dent.value);
        pose[C.rot] = (raw[C.rot] as number) - this.dent.value * this.dentSide * 46;
        pose[C.open] = (raw[C.open] as number) * (clip === null ? 1 : this.blinkAmount(clip));

        this.rig.solve(pose);
        this.shift.fill(0);
        const moving = this.renderProps(elapsed, span, steps);
        this.rig.write(pose, this.lead, this.shift);
        const reacting =
            Math.abs(this.lookAmount.value - wish) > 0.01 ||
            Math.abs(this.dent.value) > 0.003 ||
            Math.abs(this.dent.speed) > 0.04 ||
            (this.lookGoal !== null &&
                Math.abs(this.lookGoal.x - this.lookX.value) + Math.abs(this.lookGoal.y - this.lookY.value) > 0.4);
        return this.nextNeed(clip, moving || reacting, gazeX, gazeY, tailTarget);
    }

    private breathing(): number {
        const spent = this.clock % BREATH_ROUND;
        return spent < BREATHS * BREATH_MS ? spent % BREATH_MS : spent;
    }

    private snap(spring: Spring, target: number): void {
        spring.value = target;
        spring.speed = 0;
    }

    private renderProps(elapsed: number, span: number, steps: number): boolean {
        const m = this.rig.matrix;
        const pose = this.pose;
        let moving = false;
        let gone = false;
        for (const prop of this.props) {
            const { spec, now } = prop;
            const leaving = prop.leaving >= 0;
            if (!leaving) {
                prop.before.set(now);
                sampleProp(spec, this.time, now);
                if (this.sinceSwap < INERTIA_MS) {
                    const keep = Math.exp(-0.014 * this.sinceSwap) * (1 + 0.014 * this.sinceSwap);
                    for (let slot = 0; slot < PROP_COUNT; slot += 1) {
                        now[slot] = (now[slot] as number) + (prop.offset[slot] as number) * keep;
                    }
                }
                if (elapsed > 0 && elapsed <= 60) {
                    for (let slot = 0; slot < PROP_COUNT; slot += 1) {
                        prop.speed[slot] = ((now[slot] as number) - (prop.before[slot] as number)) / elapsed;
                    }
                }
            } else {
                prop.leaving += elapsed;
                moving = true;
                if (prop.leaving >= LEAVE_MS) {
                    prop.view.remove();
                    gone = true;
                    continue;
                }
                if (prop.view.shape.leave === "fade") {
                    now[5] = Math.min(now[5] as number, 1 - prop.leaving / FADE_MS);
                } else {
                    prop.speed[1] = (prop.speed[1] as number) + elapsed * GRAVITY;
                    now[0] = (now[0] as number) + (prop.speed[0] as number) * elapsed;
                    now[1] = (now[1] as number) + (prop.speed[1] as number) * elapsed;
                    now[2] = (now[2] as number) + (prop.speed[2] as number) * elapsed;
                    const shrink = clamp((prop.leaving - LEAVE_MS * 0.5) / (LEAVE_MS * 0.5));
                    now[3] = (prop.offset[3] as number) * (1 - shrink * shrink);
                }
            }

            let ax = 0;
            let ay = 0;
            let ar = 0;
            if (spec.anchor === "head") {
                ax = m[2] * -80 + m[4];
                ay = m[3] * -80 + m[5];
                ar = pose[C.rot] as number;
            } else if (spec.anchor === "face") {
                const fx = pose[C.dx] as number;
                const fy = pose[C.dy] as number;
                ax = m[0] * fx + m[2] * (fy + EYE.y) + m[4];
                ay = m[1] * fx + m[3] * (fy + EYE.y) + m[5];
                ar = pose[C.rot] as number;
            }
            const asleep = !leaving && (this.time < spec.start || this.time > spec.end + 900);
            if (spec.anchor !== "stage" && spec.follow > 0 && !prop.fresh && !asleep && elapsed <= 64) {
                for (let step = 0; step < steps; step += 1) {
                    const dt = span / steps;
                    springStep(prop.anchorX, ax, spec.follow, 0.5, dt);
                    springStep(prop.anchorY, ay, spec.follow * 1.35, 0.55, dt);
                    springStep(prop.anchorRot, ar, spec.follow, 0.45, dt);
                }
                if (
                    Math.abs(prop.anchorX.value - ax) + Math.abs(prop.anchorY.value - ay) > this.slack * 0.25 ||
                    Math.abs(prop.anchorX.speed) + Math.abs(prop.anchorY.speed) > this.slack * 4 ||
                    Math.abs(prop.anchorRot.value - ar) > this.slack * 0.3
                ) {
                    moving = true;
                }
            } else {
                this.snap(prop.anchorX, ax);
                this.snap(prop.anchorY, ay);
                this.snap(prop.anchorRot, ar);
                prop.fresh = false;
            }
            const angle = (prop.anchorRot.value * Math.PI) / 180;
            const cos = Math.cos(angle);
            const sin = Math.sin(angle);
            const scale = spec.anchor === "stage" ? 1 : (pose[C.k] as number);
            const px = (now[0] as number) * scale;
            const py = (now[1] as number) * scale;
            let x = prop.anchorX.value + px * cos - py * sin;
            let y = prop.anchorY.value + px * sin + py * cos;
            const k = (now[3] as number) * scale;
            const show = now[5] as number;
            const turn = prop.anchorRot.value + (now[2] as number);
            if (k > 0.02 && show > 0.02) {
                const [left, top, right, bottom] = this.inset(prop, k, now[4] as number, turn, now[6] as number, x, y);
                if (!leaving) {
                    const over = Math.max(left, top, -right, -bottom);
                    if (over > this.spill.amount) this.spill = { amount: over, prop: spec.id, at: Math.round(this.time) };
                }
                x += Math.max(0, left) + Math.min(0, right);
                y += Math.max(0, top) + Math.min(0, bottom);
            }
            prop.view.place(x, y, turn, k, now[4] as number, show, now[6] as number);
            const lens = prop.view.shape.lens;
            if (lens !== undefined && show > 0.05 && k > 0.05) this.magnify(x, y, lens.radius * k, (this.rig.detailed ? lens.zoom : lens.compact) * show);
        }
        if (gone) this.props = this.props.filter((prop) => prop.leaving < LEAVE_MS);
        return moving;
    }

    private inset(
        prop: LiveProp,
        k: number,
        stretch: number,
        turn: number,
        level: number,
        x: number,
        y: number,
    ): [number, number, number, number] {
        const box = propBox(prop.view.shape, level);
        const angle = (turn * Math.PI) / 180;
        const cos = Math.cos(angle);
        const sin = Math.sin(angle);
        let left = Infinity;
        let top = Infinity;
        let right = -Infinity;
        let bottom = -Infinity;
        for (const cx of [box[0], box[2]]) {
            for (const cy of [box[1], box[3]]) {
                const bx = (cx * k) / stretch;
                const by = cy * k * stretch;
                const px = x + bx * cos - by * sin;
                const py = y + bx * sin + by * cos;
                left = Math.min(left, px);
                right = Math.max(right, px);
                top = Math.min(top, py);
                bottom = Math.max(bottom, py);
            }
        }
        const frame = this.rig.frame;
        return [frame[0] - left, frame[1] - top, frame[2] - right, frame[3] - bottom];
    }

    private magnify(x: number, y: number, radius: number, zoom: number): void {
        const m = this.rig.matrix;
        const pose = this.pose;
        for (const index of [0, 1] as const) {
            const ex = (pose[C.dx] as number) + (index === 0 ? -EYE.spread : EYE.spread);
            const ey = (pose[C.dy] as number) + EYE.y;
            const dx = m[0] * ex + m[2] * ey + m[4] - x;
            const dy = m[1] * ex + m[3] * ey + m[5] - y;
            const near = clamp((radius * 1.18 - Math.hypot(dx, dy)) / (radius * 0.62));
            const amount = near * near * (3 - 2 * near) * zoom;
            const slot = index === 0 ? C.sizeL : C.sizeR;
            pose[slot] = (pose[slot] as number) * (1 + amount);
            this.shift[index * 2] = dx * amount * 0.22;
            this.shift[index * 2 + 1] = dy * amount * 0.22;
        }
    }

    private nextNeed(
        clip: Clip | null,
        moving: boolean,
        gazeX: number,
        gazeY: number,
        tailTarget: number,
    ): number {
        if (clip === null) return Infinity;
        const blinking =
            this.clock - this.blinkStart < BLINK_MS + 20 ||
            clip.blinks.some((at) => this.time >= at && this.time < at + BLINK_MS + 20);
        const now = this.pace();
        const pace = Math.max(now, this.lastPace);
        this.lastPace = now;
        if (blinking) return pace > FAST_PIXELS || this.rig.pixels > 0.35 ? 0 : SLOW_FRAME_MS - 1;
        const live = pace > FAST_PIXELS ? 0 : pace > CREEP_PIXELS ? SLOW_FRAME_MS : CREEP_FRAME_MS;
        if (
            moving ||
            this.sinceSwap < INERTIA_MS ||
            this.clock - this.glance.start < 190 ||
            Math.abs(this.faceX.value - gazeX) + Math.abs(this.faceY.value - gazeY) > this.slack ||
            Math.abs(this.tail.value - tailTarget) > this.slack ||
            Math.abs(this.tail.speed) > this.slack * 16 ||
            Math.abs(this.pull.value - 1) > this.slack * 0.002
        ) {
            return this.soon(live, clip);
        }
        const time = this.time;
        let need = this.ended ? Infinity : clip.duration - time;
        const loop = this.finishing ? null : clip.loop;
        const until = (at: number) => {
            if (at >= time) return loop !== null && at >= loop[1] ? Infinity : at - time;
            if (loop === null || at < loop[0]) return Infinity;
            return loop[1] - time + at - loop[0];
        };
        for (const [from, to] of clip.motion) {
            if (time >= from - 1 && time <= to + 1) return this.soon(live, clip);
            need = Math.min(need, until(from));
        }
        if (loop !== null) need = Math.min(need, Math.max(1, loop[1] - time));
        if (clip.source.autoBlink !== false) need = Math.min(need, this.blinkAt - this.clock);
        if (clip.source.glances === true) {
            need = Math.min(need, Math.min(this.glanceAt < this.clock ? Infinity : this.glanceAt, this.glanceBack) - this.clock);
        }
        if (this.breathes && clip.source.breathes !== false) {
            const phase = this.breathing();
            const spent = this.clock % BREATH_ROUND;
            const next = spent < (BREATHS - 1) * BREATH_MS ? BREATH_MS - phase : BREATH_ROUND - spent;
            need = Math.min(need, phase < BREATH_SPAN + this.breathStep ? this.breathStep : next);
        }
        return Math.max(0, need);
    }

    private soon(wait: number, clip: Clip): number {
        if (wait === 0) return 0;
        const until = clip.source.autoBlink === false ? wait : Math.min(wait, Math.max(0, this.blinkAt - this.clock));
        return Math.min(until, this.untilBurst(clip));
    }

    private untilBurst(clip: Clip): number {
        for (const from of clip.starts) {
            const ahead = from - this.time;
            if (ahead > CREEP_FRAME_MS) break;
            if (ahead > -START_SLACK_MS) return Math.max(0, ahead);
        }
        return CREEP_FRAME_MS;
    }

    private pace(): number {
        const v = this.speed;
        const of = (slot: number) => Math.abs(v[slot] as number);
        let travel =
            of(C.x) +
            of(C.y) +
            of(C.rot) * 2 +
            of(C.skew) * 2 +
            (of(C.sy) + of(C.k)) * 150 +
            of(C.mw) +
            of(C.m1) * 0.7 +
            of(C.m2) * 0.7 +
            (of(C.arcL) + of(C.arcR)) * 16 +
            of(C.size) * 12 +
            of(C.wide) * 100 +
            Math.abs(this.dent.speed) / 8 +
            (Math.abs(this.faceX.speed) + Math.abs(this.faceY.speed) + Math.abs(this.tail.speed) * 0.6) / 1000;
        for (const prop of this.props) {
            if ((prop.now[5] as number) < 0.05 || (prop.now[3] as number) < 0.02) continue;
            const s = prop.speed;
            const own =
                Math.max(Math.abs(s[0] as number), Math.abs(s[1] as number) * 0.7) +
                Math.abs(s[2] as number) * 0.9 +
                (Math.abs(s[3] as number) + Math.abs(s[4] as number)) * 40;
            const carried =
                (Math.abs(prop.anchorX.speed) + Math.abs(prop.anchorY.speed) + Math.abs(prop.anchorRot.speed) * 0.7) / 1000;
            travel = Math.max(travel, own + carried);
        }
        return travel * this.rig.pixels;
    }
}
