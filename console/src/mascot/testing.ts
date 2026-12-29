import type { FrameHost } from "./clock";

export function seeded(seed: number): () => number {
    let state = seed;
    return () => {
        state = (state * 16807) % 2147483647;
        return state / 2147483647;
    };
}

export class FakeHost implements FrameHost {
    time = 0;
    scheduled = 0;
    private concealed = false;
    private serial = 0;
    private frames = new Map<number, () => void>();
    private timers = new Map<number, { at: number; run: () => void }>();
    private listener: (() => void) | null = null;

    now = () => this.time;
    hidden = () => this.concealed;
    frame = (run: () => void) => {
        this.serial += 1;
        this.scheduled += 1;
        this.frames.set(this.serial, run);
        return this.serial;
    };
    dropFrame = (handle: number) => void this.frames.delete(handle);
    timer = (run: () => void, delay: number) => {
        this.serial += 1;
        this.scheduled += 1;
        this.timers.set(this.serial, { at: this.time + delay, run });
        return this.serial;
    };
    dropTimer = (handle: number) => void this.timers.delete(handle);
    onVisibility = (run: () => void) => {
        this.listener = run;
        return () => {
            this.listener = null;
        };
    };

    get waiting(): number {
        return this.frames.size + this.timers.size;
    }

    conceal(concealed: boolean): void {
        this.concealed = concealed;
        this.listener?.();
    }

    run(ms: number, step = 1000 / 60): void {
        const end = this.time + ms;
        while (this.time < end - 0.001) {
            this.time = Math.min(end, this.time + step);
            for (const [handle, timer] of [...this.timers]) {
                if (timer.at > this.time) continue;
                this.timers.delete(handle);
                timer.run();
            }
            const due = [...this.frames.values()];
            this.frames.clear();
            for (const run of due) run();
        }
    }
}

export function memoryStorage(): Pick<Storage, "getItem" | "setItem"> {
    const values = new Map<string, string>();
    return {
        getItem: (key) => values.get(key) ?? null,
        setItem: (key, value) => void values.set(key, value),
    };
}
