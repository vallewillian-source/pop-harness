export type EmojiSkin = {
    hexcode: string;
    label: string;
    labelPt: string;
    unicode: string;
    order: number;
};

export type Emoji = {
    hexcode: string;
    label: string;
    labelPt: string;
    unicode: string;
    group: number;
    order: number;
    tags: string[];
    skins: EmojiSkin[];
    search: string;
    shortcode: string;
};

export type EmojiGroup = {
    key: string;
    label: string;
    labelPt: string;
    order: number;
};

export type EmojiDataset = {
    emojis: Emoji[];
    groups: EmojiGroup[];
    byHexcode: Map<string, Emoji>;
};

type RawSkin = {
    hexcode: string;
    label?: string;
    unicode: string;
    order: number;
};

type RawEmoji = {
    hexcode: string;
    label: string;
    unicode: string;
    group?: number;
    order: number;
    tags?: string[];
    skins?: RawSkin[];
};

type RawGroupMessage = {
    key: string;
    message: string;
    order: number;
};

let loading: Promise<EmojiDataset> | null = null;

function normalize(value: string): string {
    return value
        .normalize("NFD")
        .replace(/\p{M}/gu, "")
        .toLowerCase();
}

function buildDataset(
    english: RawEmoji[],
    portuguese: RawEmoji[],
    shortcodes: Record<string, string[]>,
    groups: RawGroupMessage[],
    groupLabels: RawGroupMessage[],
): EmojiDataset {
    const portugueseByHexcode = new Map(portuguese.map((emoji) => [emoji.hexcode, emoji]));
    const labelByGroup = new Map(groupLabels.map((group) => [group.order, group.message]));
    const englishGroupByOrder = new Map(groups.map((group) => [group.order, group.message]));
    const emojis: Emoji[] = [];
    for (const raw of english) {
        if (raw.group === undefined || raw.group === 2) continue;
        if (raw.label.startsWith("regional indicator")) continue;
        const local = portugueseByHexcode.get(raw.hexcode);
        const labelPt = local?.label ?? raw.label;
        const tags = [...(raw.tags ?? []), ...(local?.tags ?? [])];
        const rawCodes = shortcodes[raw.hexcode] ?? [];
        const codes = Array.isArray(rawCodes) ? rawCodes : [rawCodes];
        const alphabetic = codes.filter((code) => /^[a-z]/.test(code));
        const shortcode = (alphabetic.length > 0 ? alphabetic : codes).sort(
            (left, right) => right.length - left.length,
        )[0] ?? "";
        const search = normalize(
            [raw.label, local?.label ?? "", ...tags, ...codes].join(" "),
        );
        const skins: EmojiSkin[] = (raw.skins ?? []).map((skin) => ({
            hexcode: skin.hexcode,
            label: skin.label ?? raw.label,
            labelPt:
                local?.skins?.find((candidate) => candidate.hexcode === skin.hexcode)?.label ??
                skin.label ??
                labelPt,
            unicode: skin.unicode,
            order: skin.order,
        }));
        emojis.push({
            hexcode: raw.hexcode,
            label: raw.label,
            labelPt,
            unicode: raw.unicode,
            group: raw.group,
            order: raw.order,
            tags,
            skins,
            search,
            shortcode,
        });
    }
    emojis.sort((left, right) => left.order - right.order);
    const byHexcode = new Map(emojis.map((emoji) => [emoji.hexcode, emoji]));
    return {
        emojis,
        groups: groups
            .filter((group) => group.order !== 2)
            .map((group) => ({
                key: group.key,
                label: englishGroupByOrder.get(group.order) ?? group.message,
                labelPt: labelByGroup.get(group.order) ?? group.message,
                order: group.order,
            })),
        byHexcode,
    };
}

export function loadEmojiData(): Promise<EmojiDataset> {
    if (loading === null) {
        loading = Promise.all([
            import("emojibase-data/en/compact.json"),
            import("emojibase-data/pt/compact.json"),
            import("emojibase-data/en/shortcodes/emojibase.json"),
            import("emojibase-data/en/messages.json"),
            import("emojibase-data/pt/messages.json"),
        ]).then(
            ([english, portuguese, shortcodes, messages, localMessages]) =>
                buildDataset(
                    english.default as RawEmoji[],
                    portuguese.default as RawEmoji[],
                    shortcodes.default as Record<string, string[]>,
                    messages.default.groups as RawGroupMessage[],
                    localMessages.default.groups as RawGroupMessage[],
                ),
            (error: unknown) => {
                loading = null;
                throw error;
            },
        );
    }
    return loading;
}

export function searchEmojis(dataset: EmojiDataset, query: string): Emoji[] {
    const terms = normalize(query)
        .split(/\s+/)
        .map((term) => term.trim())
        .filter((term) => term !== "");
    if (terms.length === 0) return [];
    return dataset.emojis.filter((emoji) =>
        terms.every((term) => emoji.search.includes(term)),
    );
}

export function emojiLabel(emoji: Emoji, locale: string): string {
    return locale === "pt-BR" ? emoji.labelPt : emoji.label;
}

export function skinLabel(skin: EmojiSkin, locale: string): string {
    return locale === "pt-BR" ? skin.labelPt : skin.label;
}

export function applySkinTone(emoji: Emoji, tone: number): string {
    if (tone <= 0 || emoji.skins.length < tone) return emoji.unicode;
    return emoji.skins[tone - 1]?.unicode ?? emoji.unicode;
}

export function mixedVariants(emoji: Emoji): EmojiSkin[] {
    return emoji.skins.length > 5 ? emoji.skins : [];
}
