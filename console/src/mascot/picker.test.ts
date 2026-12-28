import { describe, expect, it } from "vitest";
import { defineClip, type Weight } from "./clip";
import { VariantPicker } from "./picker";
import { NOVELTIES_FIRST_DAY, NOVELTIES_PER_DAY, RARE_GAP_DAYS, SEEN_KEY, createSeenStore } from "./seen";
import { memoryStorage, seeded } from "./testing";

const dayOf = (day: number) => () => new Date(2026, 0, day, 12);

const clip = (id: string, weight: Weight = "common") =>
    defineClip({ id, state: "idle", weight, duration: 2000 });

describe("VariantPicker", () => {
    it("prefers clips the user has never seen", () => {
        const seen = createSeenStore({ storage: memoryStorage(), now: dayOf(1) });
        const clips = ["a", "b", "c", "d"].map((id) => clip(id));
        for (const id of ["a", "b", "c"]) seen.mark(id);
        expect(new VariantPicker(seen, seeded(5)).pick("idle", clips).id).toBe("d");
    });

    it("spreads the novelties over weeks instead of one day", () => {
        let day = 1;
        const storage = memoryStorage();
        const clips = Array.from({ length: 60 }, (_, index) => clip(`clip-${index}`));
        const known = new Set<string>();
        const perDay: number[] = [];
        for (day = 1; day <= 40 && known.size < clips.length; day += 1) {
            const seen = createSeenStore({ storage, now: dayOf(day) });
            const picker = new VariantPicker(seen, seeded(day));
            const before = known.size;
            for (let turn = 0; turn < 80; turn += 1) {
                const chosen = picker.pick("idle", clips);
                seen.mark(chosen.id);
                known.add(chosen.id);
            }
            perDay.push(known.size - before);
        }
        expect(perDay[0]).toBe(NOVELTIES_FIRST_DAY);
        expect(Math.max(...perDay.slice(1))).toBe(NOVELTIES_PER_DAY);
        expect(perDay.length).toBeGreaterThanOrEqual(14);
        expect(known.size).toBe(60);
    });

    it("does not repeat the latest clips and respects the weights", () => {
        const seen = createSeenStore({ storage: memoryStorage(), now: dayOf(1) });
        const clips = [clip("a"), clip("b"), clip("c"), clip("d", "uncommon")];
        for (const entry of clips) seen.mark(entry.id);
        const picker = new VariantPicker(seen, seeded(9));
        const order = Array.from({ length: 1200 }, () => picker.pick("idle", clips).id);
        for (let index = 1; index < order.length; index += 1) {
            expect(order.slice(Math.max(0, index - 2), index)).not.toContain(order[index]);
        }
        const count = (id: string) => order.filter((entry) => entry === id).length;
        expect(count("a")).toBeGreaterThan(count("d"));
        expect(count("d")).toBeGreaterThan(0);
    });

    it("keeps a rare clip for another day and spaces it from the other rare ones", () => {
        const storage = memoryStorage();
        const clips = [clip("a"), clip("b"), clip("c"), clip("d"), clip("x", "rare"), clip("y", "rare"), clip("z", "rare")];
        const shown: [number, string][] = [];
        for (let day = 1; day <= 30; day += 1) {
            const seen = createSeenStore({ storage, now: dayOf(day) });
            const picker = new VariantPicker(seen, seeded(day));
            for (let turn = 0; turn < 90; turn += 1) {
                const chosen = picker.pick("idle", clips);
                seen.mark(chosen.id, chosen.weight);
                if (chosen.weight === "rare") shown.push([day, chosen.id]);
            }
        }
        expect(shown[0]?.[0]).toBeGreaterThan(1);
        expect(new Set(shown.slice(0, 3).map(([, id]) => id)).size).toBe(3);
        for (let index = 1; index < shown.length; index += 1) {
            expect((shown[index]?.[0] ?? 0) - (shown[index - 1]?.[0] ?? 0)).toBeGreaterThanOrEqual(RARE_GAP_DAYS);
        }
    });

    it("survives a broken or missing storage", () => {
        const broken = createSeenStore({ storage: { getItem: () => "{oops", setItem: () => undefined }, now: dayOf(1) });
        broken.mark("a");
        expect(broken.has("a")).toBe(true);
        const none = createSeenStore({ storage: null, now: dayOf(1) });
        none.mark("b");
        expect(none.has("b")).toBe(true);
        expect(SEEN_KEY).toMatch(/^poph-console\./);
    });
});
