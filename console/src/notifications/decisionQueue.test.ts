import { describe, expect, it, vi } from "vitest";
import {
    MAX_DECISION_CONCURRENCY,
    createDecisionQueue,
    type DecisionQueueResult,
} from "./decisionQueue";

function deferred<T>() {
    let resolve!: (value: T) => void;
    let reject!: (reason?: unknown) => void;
    const promise = new Promise<T>((res, rej) => {
        resolve = res;
        reject = rej;
    });
    return { promise, resolve, reject };
}

async function flush(times = 12): Promise<void> {
    for (let index = 0; index < times; index += 1) await Promise.resolve();
}

describe("decision queue", () => {
    it("dedupes decisions by seq while in flight and after completion", async () => {
        const calls: number[] = [];
        const pending: ReturnType<typeof deferred<string>>[] = [];
        const results: DecisionQueueResult<string>[] = [];
        const queue = createDecisionQueue<string>({
            fetch: (_org, seq) => {
                calls.push(seq);
                const flight = deferred<string>();
                pending.push(flight);
                return flight.promise;
            },
            onResult: (result) => results.push(result),
        });

        expect(queue.enqueue("org_a", 7)).toBe(true);
        expect(queue.enqueue("org_a", 7)).toBe(false);
        expect(calls).toEqual([7]);
        expect(queue.inFlight()).toBe(1);
        expect(queue.queued()).toBe(0);

        pending[0]?.resolve("first");
        await flush();
        expect(results).toEqual([{ org: "org_a", seq: 7, value: "first" }]);
        expect(queue.inFlight()).toBe(0);
        expect(queue.enqueue("org_a", 7)).toBe(false);
        expect(calls).toEqual([7]);
    });

    it("keeps at most four decisions in flight and drains the queue in order", async () => {
        const calls: number[] = [];
        const pending: ReturnType<typeof deferred<string>>[] = [];
        const results: DecisionQueueResult<string>[] = [];
        const queue = createDecisionQueue<string>({
            fetch: (_org, seq) => {
                calls.push(seq);
                const flight = deferred<string>();
                pending.push(flight);
                return flight.promise;
            },
            onResult: (result) => results.push(result),
        });

        for (let seq = 1; seq <= 6; seq += 1) {
            expect(queue.enqueue("org_a", seq)).toBe(true);
        }
        expect(MAX_DECISION_CONCURRENCY).toBe(4);
        expect(calls).toEqual([1, 2, 3, 4]);
        expect(queue.inFlight()).toBe(4);
        expect(queue.queued()).toBe(2);

        pending[0]?.resolve("one");
        await flush();
        expect(results).toEqual([{ org: "org_a", seq: 1, value: "one" }]);
        expect(calls).toEqual([1, 2, 3, 4, 5]);
        expect(queue.inFlight()).toBe(4);
        expect(queue.queued()).toBe(1);

        let next = 1;
        while (results.length < 6) {
            const flight = pending[next];
            if (flight !== undefined) flight.resolve(`value-${next + 1}`);
            next += 1;
            await flush();
        }
        expect(results.map((result) => result.seq)).toEqual([1, 2, 3, 4, 5, 6]);
        expect(queue.inFlight()).toBe(0);
        expect(queue.queued()).toBe(0);
    });

    it("drops in-flight and queued results from the previous org on org change", async () => {
        const calls: string[] = [];
        const pending = new Map<string, ReturnType<typeof deferred<string>>>();
        const results: DecisionQueueResult<string>[] = [];
        const queue = createDecisionQueue<string>({
            fetch: (org, seq) => {
                const key = `${org}:${seq}`;
                calls.push(key);
                const flight = deferred<string>();
                pending.set(key, flight);
                return flight.promise;
            },
            onResult: (result) => results.push(result),
        });

        for (let seq = 1; seq <= 6; seq += 1) queue.enqueue("org_a", seq);
        expect(calls).toEqual(["org_a:1", "org_a:2", "org_a:3", "org_a:4"]);

        queue.setOrg("org_b");
        for (let seq = 1; seq <= 4; seq += 1) queue.enqueue("org_b", seq);
        expect(calls).toEqual([
            "org_a:1",
            "org_a:2",
            "org_a:3",
            "org_a:4",
            "org_b:1",
            "org_b:2",
            "org_b:3",
            "org_b:4",
        ]);
        expect(queue.inFlight()).toBe(4);

        for (let seq = 1; seq <= 4; seq += 1) pending.get(`org_a:${seq}`)?.resolve("stale");
        await flush();
        expect(results).toEqual([]);
        expect(calls).not.toContain("org_a:5");
        expect(calls).not.toContain("org_a:6");

        for (let seq = 1; seq <= 4; seq += 1) pending.get(`org_b:${seq}`)?.resolve(`fresh-${seq}`);
        await flush();
        expect(results).toEqual([
            { org: "org_b", seq: 1, value: "fresh-1" },
            { org: "org_b", seq: 2, value: "fresh-2" },
            { org: "org_b", seq: 3, value: "fresh-3" },
            { org: "org_b", seq: 4, value: "fresh-4" },
        ]);
    });

    it("reports errors, releases the slot, and continues with the next decision", async () => {
        const error = new Error("offline");
        const pending: ReturnType<typeof deferred<string>>[] = [];
        const results: DecisionQueueResult<string>[] = [];
        const failures: Array<{ error: unknown; seq: number; org: string }> = [];
        const queue = createDecisionQueue<string>({
            fetch: (_org, seq) => {
                if (seq === 1) return Promise.reject(error);
                const flight = deferred<string>();
                pending.push(flight);
                return flight.promise;
            },
            onResult: (result) => results.push(result),
            onError: (failure, task) => failures.push({ error: failure, seq: task.seq, org: task.org }),
        });

        queue.enqueue("org_a", 1);
        queue.enqueue("org_a", 2);
        queue.enqueue("org_a", 3);
        await flush();
        expect(failures).toEqual([{ error, seq: 1, org: "org_a" }]);
        expect(pending).toHaveLength(2);
        pending[0]?.resolve("two");
        pending[1]?.resolve("three");
        await flush();
        expect(results).toEqual([
            { org: "org_a", seq: 2, value: "two" },
            { org: "org_a", seq: 3, value: "three" },
        ]);
        expect(queue.inFlight()).toBe(0);
        expect(queue.queued()).toBe(0);
    });

    it("treats a synchronous fetch throw as a rejected decision", async () => {
        const failures: number[] = [];
        const results: DecisionQueueResult<string>[] = [];
        const queue = createDecisionQueue<string>({
            fetch: (_org, seq) => {
                if (seq === 1) throw new Error("boom");
                return "ok";
            },
            onResult: (result) => results.push(result),
            onError: (_error, task) => failures.push(task.seq),
        });

        queue.enqueue("org_a", 1);
        queue.enqueue("org_a", 2);
        await flush();
        expect(failures).toEqual([1]);
        expect(results).toEqual([{ org: "org_a", seq: 2, value: "ok" }]);
        expect(queue.inFlight()).toBe(0);
    });

    it("drops pending work on dispose", async () => {
        const pending: ReturnType<typeof deferred<string>>[] = [];
        const results: DecisionQueueResult<string>[] = [];
        const queue = createDecisionQueue<string>({
            fetch: () => {
                const flight = deferred<string>();
                pending.push(flight);
                return flight.promise;
            },
            onResult: (result) => results.push(result),
        });

        queue.enqueue("org_a", 1);
        queue.enqueue("org_a", 2);
        queue.dispose();
        expect(queue.inFlight()).toBe(0);
        expect(queue.queued()).toBe(0);
        pending[0]?.resolve("late");
        await flush();
        expect(results).toEqual([]);
    });

    it("does not reset state when setOrg keeps the current org", async () => {
        const calls: number[] = [];
        const pending: ReturnType<typeof deferred<string>>[] = [];
        const queue = createDecisionQueue<string>({
            fetch: (_org, seq) => {
                calls.push(seq);
                const flight = deferred<string>();
                pending.push(flight);
                return flight.promise;
            },
            onResult: vi.fn(),
        });

        queue.enqueue("org_a", 1);
        queue.setOrg("org_a");
        expect(queue.enqueue("org_a", 1)).toBe(false);
        expect(calls).toEqual([1]);
        queue.enqueue("org_a", 2);
        expect(calls).toEqual([1, 2]);
    });
});
