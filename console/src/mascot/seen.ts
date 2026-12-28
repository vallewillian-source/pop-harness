import type { Weight } from "./clip";

export const SEEN_KEY = "poph-console.mascot-seen";
export const NOVELTIES_PER_DAY = 3;
export const UNCOMMON_PER_DAY = 1;
export const NOVELTIES_FIRST_DAY = 8;
export const RARE_GAP_DAYS = 3;
export const RARE_REPEAT_DAYS = 21;

const DAY_MS = 24 * 60 * 60 * 1000;

export type SeenStore = {
    has: (id: string) => boolean;
    mark: (id: string, weight?: Weight, drawn?: boolean) => void;
    novelties: (weight?: Weight) => number;
    rareReady: (id: string) => boolean;
    rested: (id: string, days: number) => boolean;
    recent: string[];
};

type Record = { v: 2; seen: string[]; day: number; used: number; odd: number; first: number; rare: number; rares: { [id: string]: number } };

export type SeenOptions = {
    storage?: Pick<Storage, "getItem" | "setItem"> | null;
    now?: () => Date;
};

function browserStorage(): Pick<Storage, "getItem" | "setItem"> | null {
    try {
        return window.localStorage;
    } catch {
        return null;
    }
}

function parse(text: string | null, day: number): Record {
    const empty: Record = { v: 2, seen: [], day, used: 0, odd: 0, first: day, rare: 0, rares: {} };
    try {
        const parsed = JSON.parse(text ?? "null") as Partial<Record> | null;
        if (parsed === null || parsed.v !== 2 || !Array.isArray(parsed.seen)) return empty;
        const rares = Object.entries(parsed.rares ?? {}).filter(([, value]) => Number.isFinite(value));
        return {
            v: 2,
            seen: parsed.seen.filter((id): id is string => typeof id === "string"),
            day: Number(parsed.day) || 0,
            used: Number(parsed.used) || 0,
            odd: Number(parsed.odd) || 0,
            first: Number(parsed.first) || day,
            rare: Number(parsed.rare) || 0,
            rares: Object.fromEntries(rares),
        };
    } catch {
        return empty;
    }
}

export function createSeenStore(options: SeenOptions = {}): SeenStore {
    const storage = options.storage === undefined ? browserStorage() : options.storage;
    const now = options.now ?? (() => new Date());
    const today = () => {
        const date = now();
        return Math.floor(Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) / DAY_MS);
    };
    const read = (): Record => {
        try {
            return parse(storage?.getItem(SEEN_KEY) ?? null, today());
        } catch {
            return parse(null, today());
        }
    };

    let memory = read();

    const roll = () => {
        const day = today();
        if (memory.day !== day) memory = { ...memory, day, used: 0, odd: 0 };
    };
    const merge = () => {
        const stored = read();
        memory = {
            ...memory,
            seen: [...new Set([...stored.seen, ...memory.seen])],
            used: stored.day === memory.day ? Math.max(stored.used, memory.used) : memory.used,
            odd: stored.day === memory.day ? Math.max(stored.odd, memory.odd) : memory.odd,
            rare: Math.max(stored.rare, memory.rare),
            rares: { ...stored.rares, ...memory.rares },
        };
        roll();
    };

    return {
        has: (id) => memory.seen.includes(id),
        mark: (id, weight = "common", drawn = true) => {
            merge();
            const known = memory.seen.includes(id);
            if (known && weight !== "rare") return;
            if (weight === "rare") {
                memory = { ...memory, rare: drawn ? memory.day : memory.rare, rares: { ...memory.rares, [id]: memory.day } };
            } else if (drawn) {
                memory = weight === "uncommon" ? { ...memory, odd: memory.odd + 1 } : { ...memory, used: memory.used + 1 };
            }
            if (!known) memory = { ...memory, seen: [...memory.seen, id] };
            try {
                storage?.setItem(SEEN_KEY, JSON.stringify(memory));
            } catch {
                return;
            }
        },
        novelties: (weight = "common") => {
            roll();
            const opening = memory.first === memory.day;
            if (weight === "uncommon") return opening ? 0 : Math.max(0, UNCOMMON_PER_DAY - memory.odd);
            return Math.max(0, (opening ? NOVELTIES_FIRST_DAY : NOVELTIES_PER_DAY) - memory.used);
        },
        rareReady: (id) => {
            roll();
            if (memory.first === memory.day) return false;
            return memory.day - memory.rare >= RARE_GAP_DAYS && memory.day - (memory.rares[id] ?? 0) >= RARE_REPEAT_DAYS;
        },
        rested: (id, days) => {
            roll();
            return memory.day - (memory.rares[id] ?? 0) >= days;
        },
        recent: [],
    };
}
