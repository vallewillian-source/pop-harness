export type FrameHost = {
    now: () => number;
    frame: (run: () => void) => number;
    dropFrame: (handle: number) => void;
    timer: (run: () => void, delay: number) => number;
    dropTimer: (handle: number) => void;
    hidden: () => boolean;
    onVisibility: (run: () => void) => () => void;
};

export type ClockClient = {
    advance: (elapsed: number) => number;
};

export const FRAME_MS = 1000 / 60;
const TIMER_FLOOR = 40;
const LONGEST_STEP = 120;

export const browserHost: FrameHost = {
    now: () => performance.now(),
    frame: (run) => window.requestAnimationFrame(run),
    dropFrame: (handle) => window.cancelAnimationFrame(handle),
    timer: (run, delay) => window.setTimeout(run, delay),
    dropTimer: (handle) => window.clearTimeout(handle),
    hidden: () => document.hidden,
    onVisibility: (run) => {
        document.addEventListener("visibilitychange", run);
        return () => document.removeEventListener("visibilitychange", run);
    },
};

type Seat = { client: ClockClient; last: number; due: number; planned: boolean };

export class MascotClock {
    speed = 1;
    frames = 0;
    private readonly seats = new Map<ClockClient, Seat>();
    private frameHandle: number | null = null;
    private timerHandle: number | null = null;
    private timerDue = Infinity;
    private stopListening: (() => void) | null = null;

    constructor(
        private readonly host: FrameHost = browserHost,
        private readonly step = FRAME_MS,
    ) {}

    get running(): boolean {
        return this.frameHandle !== null || this.timerHandle !== null;
    }

    add(client: ClockClient): void {
        if (this.seats.has(client)) return;
        const now = this.host.now();
        this.seats.set(client, { client, last: now, due: now, planned: false });
        this.stopListening ??= this.host.onVisibility(() => this.visibility());
        this.plan();
    }

    remove(client: ClockClient): void {
        this.seats.delete(client);
        if (this.seats.size === 0) {
            this.halt();
            this.stopListening?.();
            this.stopListening = null;
        }
    }

    wake(client: ClockClient): void {
        const seat = this.seats.get(client);
        if (seat === undefined) return;
        seat.due = this.host.now();
        this.plan();
    }

    private visibility(): void {
        if (this.host.hidden()) {
            this.halt();
            return;
        }
        const now = this.host.now();
        for (const seat of this.seats.values()) {
            seat.last = now;
            seat.due = now;
            seat.planned = false;
        }
        this.plan();
    }

    private halt(): void {
        if (this.frameHandle !== null) this.host.dropFrame(this.frameHandle);
        if (this.timerHandle !== null) this.host.dropTimer(this.timerHandle);
        this.frameHandle = null;
        this.timerHandle = null;
        this.timerDue = Infinity;
    }

    private plan(): void {
        if (this.host.hidden() || this.seats.size === 0 || this.frameHandle !== null) return;
        let due = Infinity;
        for (const seat of this.seats.values()) due = Math.min(due, seat.due);
        if (due === Infinity) {
            this.halt();
            return;
        }
        const wait = due - this.host.now();
        if (wait > TIMER_FLOOR) {
            if (this.timerHandle !== null) {
                if (Math.abs(this.timerDue - due) < 1) return;
                this.host.dropTimer(this.timerHandle);
            }
            this.timerDue = due;
            this.timerHandle = this.host.timer(() => {
                this.timerHandle = null;
                this.timerDue = Infinity;
                this.requestFrame();
            }, wait - 4);
            return;
        }
        if (this.timerHandle !== null) {
            this.host.dropTimer(this.timerHandle);
            this.timerHandle = null;
            this.timerDue = Infinity;
        }
        this.requestFrame();
    }

    private requestFrame(): void {
        if (this.frameHandle !== null || this.host.hidden()) return;
        this.frameHandle = this.host.frame(() => {
            this.frameHandle = null;
            this.beat();
        });
    }

    private beat(): void {
        const now = this.host.now();
        for (const seat of [...this.seats.values()]) {
            if (seat.due - now > 5 || now - seat.last < this.step - 5) continue;
            const real = now - seat.last;
            const elapsed = (seat.planned ? real : Math.min(real, LONGEST_STEP)) * this.speed;
            seat.last = now;
            this.frames += 1;
            const wait = seat.client.advance(elapsed);
            const distant = wait > this.step;
            seat.planned = distant;
            seat.due = wait === Infinity ? Infinity : now + (distant ? wait / this.speed : this.step - 2);
        }
        this.plan();
    }
}
