import type { Clip, Weight } from "./clip";
import type { SeenStore } from "./seen";

const SHARE: { [K in Weight]: number } = { common: 6, uncommon: 1, rare: 1 };
const MEMORY = 3;
const TRAIL = 24;
export const RARE_CHANCE = 0.06;
export const NOVELTY_CHANCE = 0.25;

export class VariantPicker {
    constructor(
        private readonly seen: SeenStore,
        private readonly random: () => number = Math.random,
    ) {}

    pick(group: string, offered: readonly Clip[]): Clip {
        if (offered.length === 0) throw new Error(`mascot: no clips for "${group}"`);
        return this.remember(this.rare(offered) ?? this.novelty(offered) ?? this.repeat(offered));
    }

    remember(clip: Clip): Clip {
        const { recent } = this.seen;
        this.seen.recent = [...recent.filter((id) => id !== clip.id), clip.id].slice(-TRAIL);
        return clip;
    }

    private rare(offered: readonly Clip[]): Clip | null {
        if (offered.every((clip) => clip.weight === "rare")) return null;
        const ready = offered.filter((clip) => clip.weight === "rare" && this.seen.rareReady(clip.id));
        if (ready.length === 0 || this.random() >= RARE_CHANCE) return null;
        const unseen = ready.filter((clip) => !this.seen.has(clip.id));
        return this.weighted(unseen.length > 0 ? unseen : ready);
    }

    private novelty(offered: readonly Clip[]): Clip | null {
        const known = offered.filter((clip) => this.seen.has(clip.id)).length;
        const fresh = (weight: Weight) => offered.filter((clip) => clip.weight === weight && !this.seen.has(clip.id));
        const common = fresh("common");
        if (common.length > 0 && (known < 2 || (this.seen.novelties() > 0 && this.random() < NOVELTY_CHANCE))) {
            return this.weighted(common);
        }
        const uncommon = fresh("uncommon");
        if (uncommon.length > 0 && this.seen.novelties("uncommon") > 0 && this.random() < NOVELTY_CHANCE) return this.weighted(uncommon);
        return null;
    }

    private repeat(offered: readonly Clip[]): Clip {
        const plain = offered.filter((clip) => clip.weight !== "rare");
        const known = plain.filter((clip) => this.seen.has(clip.id));
        const pool = known.length > 0 ? known : plain.length > 0 ? plain : offered;
        const memory = Math.min(MEMORY, Math.floor(pool.length / 2));
        const avoid = memory === 0 ? [] : this.seen.recent.filter((id) => pool.some((clip) => clip.id === id)).slice(-memory);
        return this.weighted(pool.filter((clip) => !avoid.includes(clip.id)));
    }

    private weighted(clips: readonly Clip[]): Clip {
        const total = clips.reduce((sum, clip) => sum + SHARE[clip.weight], 0);
        let point = this.random() * total;
        for (const clip of clips) {
            point -= SHARE[clip.weight];
            if (point < 0) return clip;
        }
        return clips[clips.length - 1] as Clip;
    }
}
