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
    erased: () => import("./more/moments"),
    online: () => import("./more/moments"),
    dizzy: () => import("./more/moments"),
    sulk: () => import("./more/moments"),
};

const MORE: readonly Shelf[] = [
    () => import("./more/thinking"),
    () => import("./more/writing"),
    () => import("./more/idle"),
    () => import("./more/moments"),
    () => import("./more/using"),
    () => import("./more/searching"),
    () => import("./more/play"),
];

const DATES: Shelf = () => import("./more/dates");

const WARM_ORDER: readonly MascotState[] = [
    "thinking",
    "writing",
    "searching",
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
    private dated: Promise<void> | null = null;
    private readonly shelves = new Map<MascotState, readonly Clip[]>();
    private readonly loading = new Map<MascotState, Promise<void>>();
    private readonly more: readonly Shelf[];

    constructor(
        private readonly source: { [K in MascotState]: Shelf } = SHELVES,
        more?: readonly Shelf[],
    ) {
        this.more = more ?? (source === SHELVES ? MORE : []);
    }

    get(state: MascotState): readonly Clip[] {
        return this.shelves.get(state) ?? [];
    }

    warm(): Promise<void> {
        this.warming ??= WARM_ORDER.reduce((queue, state) => queue.then(() => this.load(state)), Promise.resolve()).then(() =>
            this.more.reduce(
                (queue, shelf) => queue.then(shelf).then(
                    (module) => this.put(module.default),
                    () => undefined,
                ),
                Promise.resolve(),
            ),
        );
        return this.warming;
    }

    dates(): Promise<void> {
        this.dated ??= DATES().then(
            (module) => this.put(module.default),
            () => {
                this.dated = null;
            },
        );
        return this.dated;
    }

    load(state: MascotState): Promise<void> {
        const running = this.loading.get(state);
        if (running !== undefined) return running;
        const job = this.source[state]()
            .then((module) => {
                this.put(module.default);
                if (!this.shelves.has(state)) this.shelves.set(state, []);
            })
            .catch(() => {
                this.loading.delete(state);
            });
        this.loading.set(state, job);
        return job;
    }

    private put(clips: readonly Clip[]): void {
        for (const clip of clips) {
            const shelf = this.get(clip.state);
            if (!shelf.some((other) => other.id === clip.id)) this.shelves.set(clip.state, [...shelf, clip]);
        }
    }
}
