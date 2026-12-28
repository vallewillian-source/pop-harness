import { describe, expect, it } from "vitest";
import { MascotClock } from "./clock";
import { ClipLibrary } from "./clips";
import { mountMascot } from "./engine";
import { createSeenStore } from "./seen";
import { FakeHost, memoryStorage, seeded } from "./testing";

async function mounted(reduced = false) {
    const host = new FakeHost();
    const clock = new MascotClock(host);
    const swaps: string[] = [];
    const library = new ClipLibrary();
    await Promise.all((["idle", "thinking", "writing", "done"] as const).map((state) => library.load(state)));
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    const handle = await mountMascot(svg, {
        size: 64,
        state: "idle",
        clock,
        library,
        reduced,
        random: seeded(2),
        seen: createSeenStore({ storage: memoryStorage(), today: () => "day" }),
        onSwap: (clip) => swaps.push(clip.id),
    });
    await Promise.resolve();
    handle.run(true);
    return { host, clock, handle, swaps, svg };
}

describe("MascotClock", () => {
    it("schedules nothing while the tab is hidden and resumes without skipping ahead", async () => {
        const { host, clock, handle, svg } = await mounted();
        handle.request("writing");
        await Promise.resolve();
        host.run(1500);
        expect(host.waiting).toBeGreaterThan(0);
        host.conceal(true);
        expect(host.waiting).toBe(0);
        const scheduled = host.scheduled;
        const frozen = svg.innerHTML;
        const frames = clock.frames;
        host.run(60000, 500);
        expect(host.waiting).toBe(0);
        expect(host.scheduled).toBe(scheduled);
        expect(clock.frames).toBe(frames);
        expect(svg.innerHTML).toBe(frozen);
        host.conceal(false);
        host.run(100);
        expect(clock.frames).toBeGreaterThan(frames);
    });

    it("stops when the mascot leaves the screen", async () => {
        const { host, clock, handle } = await mounted();
        host.run(500);
        handle.run(false);
        expect(clock.running).toBe(false);
        expect(host.waiting).toBe(0);
    });

    it("rests between small movements while idle", async () => {
        const { host, clock } = await mounted();
        host.run(1000);
        const before = clock.frames;
        host.run(6000);
        expect(clock.frames - before).toBeLessThan(6 * 16);
    });

    it("draws one still pose per state with reduced motion", async () => {
        const { host, clock, handle, swaps } = await mounted(true);
        host.run(3000);
        expect(clock.frames).toBe(1);
        expect(host.waiting).toBe(0);
        handle.request("thinking");
        await new Promise((resolve) => setTimeout(resolve, 0));
        host.run(3000);
        expect(swaps).toEqual(["idle.alive", "thinking.balance"]);
        expect(host.waiting).toBe(0);
    });
});
