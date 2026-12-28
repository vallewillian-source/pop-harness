import { describe, expect, it } from "vitest";
import { defineClip, type Weight } from "./clip";
import { VariantPicker } from "./picker";
import { NOVELTIES_FIRST_DAY, NOVELTIES_PER_DAY, SEEN_KEY, createSeenStore } from "./seen";
import { memoryStorage, seeded } from "./testing";

const clip = (id: string, weight: Weight = "common") =>
    defineClip({ id, state: "idle", weight, duration: 2000 });

describe("VariantPicker", () => {
    it("prefers clips the user has never seen", () => {
        const seen = createSeenStore({ storage: memoryStorage(), today: () => "one" });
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
            const seen = createSeenStore({ storage, today: () => `day-${day}` });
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
        const seen = createSeenStore({ storage: memoryStorage(), today: () => "one" });
        const clips = [clip("a"), clip("b"), clip("c"), clip("d", "uncommon"), clip("e", "rare")];
        for (const entry of clips) seen.mark(entry.id);
        const picker = new VariantPicker(seen, seeded(9));
        const order = Array.from({ length: 1200 }, () => picker.pick("idle", clips).id);
        for (let index = 1; index < order.length; index += 1) {
            expect(order.slice(Math.max(0, index - 3), index)).not.toContain(order[index]);
        }
        const count = (id: string) => order.filter((entry) => entry === id).length;
        expect(count("a")).toBeGreaterThan(count("d"));
        expect(count("d")).toBeGreaterThan(count("e"));
        expect(count("e")).toBeGreaterThan(0);
    });

    it("survives a broken or missing storage", () => {
        const broken = createSeenStore({ storage: { getItem: () => "{oops", setItem: () => undefined }, today: () => "one" });
        broken.mark("a");
        expect(broken.has("a")).toBe(true);
        const none = createSeenStore({ storage: null, today: () => "one" });
        none.mark("b");
        expect(none.has("b")).toBe(true);
        expect(SEEN_KEY).toMatch(/^poph-console\./);
    });
});
