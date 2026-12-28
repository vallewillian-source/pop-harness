export class SwapMeter {
    total = 0;
    worst = 0;
    shortest = Infinity;
    private times: number[] = [];
    private listeners = new Set<() => void>();
    private version = 0;

    readonly mark = (): void => {
        const now = performance.now();
        const last = this.times[this.times.length - 1];
        if (last !== undefined) this.shortest = Math.min(this.shortest, now - last);
        this.times = [...this.times.filter((time) => now - time < 1000), now];
        this.total += 1;
        this.worst = Math.max(this.worst, this.times.length);
        this.publish();
    };

    lastSecond(): number {
        const now = performance.now();
        return this.times.filter((time) => now - time < 1000).length;
    }

    readonly subscribe = (listener: () => void): (() => void) => {
        this.listeners.add(listener);
        return () => this.listeners.delete(listener);
    };

    readonly snapshot = (): number => this.version;

    private publish(): void {
        this.version += 1;
        for (const listener of this.listeners) listener();
    }
}
