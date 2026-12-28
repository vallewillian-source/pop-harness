import type { Clip, MascotState } from "../clip";

type Shelf = () => Promise<{ default: Clip[] }>;

const SHELVES: { [K in MascotState]: Shelf } = {
    idle: () => import("./idle"),
    thinking: () => import("./thinking"),
    writing: () => import("./writing"),
    searching: () => import("./searching"),
    reading: () => import("./reading"),
    approval: () => import("./moments"),
    done: () => import("./moments"),
    error: () => import("./moments"),
};

export class ClipLibrary {
    private readonly shelves = new Map<MascotState, readonly Clip[]>();
    private readonly loading = new Map<MascotState, Promise<void>>();

    constructor(private readonly source: { [K in MascotState]: Shelf } = SHELVES) {}

    get(state: MascotState): readonly Clip[] {
        return this.shelves.get(state) ?? [];
    }

    load(state: MascotState): Promise<void> {
        const running = this.loading.get(state);
        if (running !== undefined) return running;
        const job = this.source[state]()
            .then((module) => {
                this.shelves.set(
                    state,
                    module.default.filter((clip) => clip.state === state),
                );
            })
            .catch(() => {
                this.loading.delete(state);
            });
        this.loading.set(state, job);
        return job;
    }
}
