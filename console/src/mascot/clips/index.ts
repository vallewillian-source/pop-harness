import type { Clip, MascotState } from "../clip";

type Shelf = () => Promise<{ default: Clip[] }>;

const SHELVES: { [K in MascotState]: Shelf } = {
    idle: () => import("./idle"),
    listening: () => import("./listening"),
    thinking: () => import("./thinking"),
    patience: () => import("./patience"),
    writing: () => import("./writing"),
    searching: () => import("./searching"),
    reading: () => import("./reading"),
    using: () => import("./using"),
    approval: () => import("./approval"),
    done: () => import("./done"),
    declined: () => import("./trouble"),
    error: () => import("./trouble"),
    offline: () => import("./trouble"),
    hello: () => import("./company"),
    noticed: () => import("./company"),
    nudge: () => import("./company"),
    asleep: () => import("./sleep"),
    waking: () => import("./sleep"),
};

const WARM_ORDER: readonly MascotState[] = [
    "thinking",
    "writing",
    "listening",
    "done",
    "error",
    "approval",
    "using",
    "reading",
    "nudge",
    "patience",
    "asleep",
];

export class ClipLibrary {
    private warming: Promise<void> | null = null;

    private readonly shelves = new Map<MascotState, readonly Clip[]>();
    private readonly loading = new Map<MascotState, Promise<void>>();

    constructor(private readonly source: { [K in MascotState]: Shelf } = SHELVES) {}

    get(state: MascotState): readonly Clip[] {
        return this.shelves.get(state) ?? [];
    }

    warm(): Promise<void> {
        this.warming ??= WARM_ORDER.reduce((queue, state) => queue.then(() => this.load(state)), Promise.resolve());
        return this.warming;
    }

    load(state: MascotState): Promise<void> {
        const running = this.loading.get(state);
        if (running !== undefined) return running;
        const job = this.source[state]()
            .then((module) => {
                for (const clip of module.default) {
                    if (this.shelves.has(clip.state)) continue;
                    this.shelves.set(
                        clip.state,
                        module.default.filter((other) => other.state === clip.state),
                    );
                }
                if (!this.shelves.has(state)) this.shelves.set(state, []);
            })
            .catch(() => {
                this.loading.delete(state);
            });
        this.loading.set(state, job);
        return job;
    }
}
