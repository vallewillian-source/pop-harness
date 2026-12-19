export const MAX_DECISION_CONCURRENCY = 4;

export type DecisionQueueResult<T> = {
    org: string;
    seq: number;
    value: T;
};

export type DecisionQueueOptions<T> = {
    fetch: (org: string, seq: number) => Promise<T> | T;
    onResult: (result: DecisionQueueResult<T>) => void;
    onError?: (error: unknown, task: { org: string; seq: number }) => void;
    maxInFlight?: number;
};

export type DecisionQueue = {
    enqueue: (org: string, seq: number) => boolean;
    setOrg: (org: string | null) => void;
    dispose: () => void;
    inFlight: () => number;
    queued: () => number;
};

type Task = {
    org: string;
    seq: number;
};

type State = {
    org: string | null;
    seen: Set<number>;
    queue: Task[];
    inFlight: number;
};

function freshState(org: string | null): State {
    return { org, seen: new Set<number>(), queue: [], inFlight: 0 };
}

export function createDecisionQueue<T>(options: DecisionQueueOptions<T>): DecisionQueue {
    const limit = Math.max(
        1,
        Math.trunc(
            options.maxInFlight === undefined ? MAX_DECISION_CONCURRENCY : options.maxInFlight,
        ),
    );
    let state = freshState(null);

    const pump = (current: State): void => {
        while (current === state && current.inFlight < limit && current.queue.length > 0) {
            const task = current.queue.shift();
            if (task === undefined) return;
            current.inFlight += 1;
            let promise: Promise<T>;
            try {
                promise = Promise.resolve(options.fetch(task.org, task.seq));
            } catch (error) {
                promise = Promise.reject(error);
            }
            promise.then(
                (value) => {
                    if (current !== state) return;
                    current.inFlight -= 1;
                    try {
                        options.onResult({ org: task.org, seq: task.seq, value });
                    } catch {
                        return;
                    } finally {
                        pump(current);
                    }
                },
                (error: unknown) => {
                    if (current !== state) return;
                    current.inFlight -= 1;
                    try {
                        options.onError?.(error, { org: task.org, seq: task.seq });
                    } catch {
                        return;
                    } finally {
                        pump(current);
                    }
                },
            );
        }
    };

    const setOrg = (org: string | null): void => {
        if (state.org === org) return;
        state = freshState(org);
    };

    return {
        enqueue(org: string, seq: number): boolean {
            if (!Number.isSafeInteger(seq) || seq < 0) return false;
            if (state.org !== org) setOrg(org);
            if (state.seen.has(seq)) return false;
            state.seen.add(seq);
            state.queue.push({ org, seq });
            pump(state);
            return true;
        },
        setOrg,
        dispose(): void {
            state = freshState(null);
        },
        inFlight(): number {
            return state.inFlight;
        },
        queued(): number {
            return state.queue.length;
        },
    };
}
