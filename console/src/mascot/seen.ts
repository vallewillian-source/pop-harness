export const SEEN_KEY = "poph-console.mascot-seen";
export const NOVELTIES_PER_DAY = 4;
export const NOVELTIES_FIRST_DAY = 8;

export type SeenStore = {
    has: (id: string) => boolean;
    mark: (id: string) => void;
    novelties: () => number;
};

type Record = { v: 1; seen: string[]; day: string; used: number; first: string };

export type SeenOptions = {
    storage?: Pick<Storage, "getItem" | "setItem"> | null;
    today?: () => string;
};

function localDay(): string {
    const now = new Date();
    return `${now.getFullYear()}-${now.getMonth() + 1}-${now.getDate()}`;
}

function browserStorage(): Pick<Storage, "getItem" | "setItem"> | null {
    try {
        return window.localStorage;
    } catch {
        return null;
    }
}

export function createSeenStore(options: SeenOptions = {}): SeenStore {
    const storage = options.storage === undefined ? browserStorage() : options.storage;
    const today = options.today ?? localDay;

    const read = (): Record => {
        const empty: Record = { v: 1, seen: [], day: today(), used: 0, first: today() };
        try {
            const parsed = JSON.parse(storage?.getItem(SEEN_KEY) ?? "null") as Partial<Record> | null;
            if (parsed === null || parsed.v !== 1 || !Array.isArray(parsed.seen)) return empty;
            return {
                v: 1,
                seen: parsed.seen.filter((id): id is string => typeof id === "string"),
                day: String(parsed.day ?? ""),
                used: Number(parsed.used) || 0,
                first: String(parsed.first ?? empty.first),
            };
        } catch {
            return empty;
        }
    };

    let memory = read();

    const roll = () => {
        const day = today();
        if (memory.day !== day) memory = { ...memory, day, used: 0 };
    };

    return {
        has: (id) => memory.seen.includes(id),
        mark: (id) => {
            const stored = read();
            const seen = [...new Set([...stored.seen, ...memory.seen])];
            memory = { ...memory, seen, used: stored.day === memory.day ? Math.max(stored.used, memory.used) : memory.used };
            roll();
            if (memory.seen.includes(id)) return;
            memory = { ...memory, seen: [...memory.seen, id], used: memory.used + 1 };
            try {
                storage?.setItem(SEEN_KEY, JSON.stringify(memory));
            } catch {
                return;
            }
        },
        novelties: () => {
            roll();
            const allowance = memory.first === memory.day ? NOVELTIES_FIRST_DAY : NOVELTIES_PER_DAY;
            return Math.max(0, allowance - memory.used);
        },
    };
}
