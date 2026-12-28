import type { Clip, Weight } from "./clip";
import type { SeenStore } from "./seen";

const COPIES: { [K in Weight]: number } = { common: 4, uncommon: 2, rare: 1 };

export class VariantPicker {
    private bags = new Map<string, string[]>();
    private recent: string[] = [];

    constructor(
        private readonly seen: SeenStore,
        private readonly random: () => number = Math.random,
    ) {}

    pick(group: string, clips: readonly Clip[]): Clip {
        if (clips.length === 0) throw new Error(`mascot: no clips for "${group}"`);
        const memory = Math.min(3, Math.ceil(clips.length / 2));
        const avoid = clips.length === 1 ? [] : this.recent.filter((id) => clips.some((clip) => clip.id === id)).slice(-memory);
        const fresh = clips.filter((clip) => !this.seen.has(clip.id) && !avoid.includes(clip.id));
        const known = clips.filter((clip) => this.seen.has(clip.id));
        const allowed = known.length === 0 || this.seen.novelties() > 0;
        const chosen =
            fresh.length > 0 && (allowed || known.every((clip) => avoid.includes(clip.id)) && known.length < 2)
                ? this.weighted(fresh)
                : this.draw(group, known.length > 0 ? known : clips, avoid);
        this.recent = [...this.recent.filter((id) => id !== chosen.id), chosen.id].slice(-24);
        return chosen;
    }

    private weighted(clips: readonly Clip[]): Clip {
        const total = clips.reduce((sum, clip) => sum + COPIES[clip.weight], 0);
        let point = this.random() * total;
        for (const clip of clips) {
            point -= COPIES[clip.weight];
            if (point < 0) return clip;
        }
        return clips[clips.length - 1] as Clip;
    }

    private draw(group: string, clips: readonly Clip[], avoid: readonly string[]): Clip {
        const byId = new Map(clips.map((clip) => [clip.id, clip]));
        let bag = (this.bags.get(group) ?? []).filter((id) => byId.has(id));
        let slot = bag.findIndex((id) => !avoid.includes(id));
        if (slot === -1) {
            bag = this.shuffle(clips.flatMap((clip) => Array.from({ length: COPIES[clip.weight] }, () => clip.id)));
            slot = bag.findIndex((id) => !avoid.includes(id));
            if (slot === -1) slot = 0;
        }
        const [id] = bag.splice(slot, 1);
        this.bags.set(group, bag);
        return byId.get(id as string) as Clip;
    }

    private shuffle(ids: string[]): string[] {
        for (let index = ids.length - 1; index > 0; index -= 1) {
            const other = Math.floor(this.random() * (index + 1));
            [ids[index], ids[other]] = [ids[other] as string, ids[index] as string];
        }
        return ids;
    }
}
