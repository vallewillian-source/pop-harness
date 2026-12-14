import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { SofaModal } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import "../../styles/emoji-picker.css";
import {
    applySkinTone,
    emojiLabel,
    loadEmojiData,
    mixedVariants,
    searchEmojis,
    skinLabel,
    type Emoji,
    type EmojiDataset,
} from "./emojiData";
import { filterSupported } from "./emojiSupport";
import { useRecentEmojis } from "./useRecentEmojis";

const DEFAULT_COLUMNS = 8;
const SKIN_KEYS = [
    "conversation.emojiSkinDefault",
    "conversation.emojiSkinLight",
    "conversation.emojiSkinMediumLight",
    "conversation.emojiSkinMedium",
    "conversation.emojiSkinMediumDark",
    "conversation.emojiSkinDark",
] as const;

type Category = "recents" | number;

export type EmojiPickerProps = {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    onSelect: (emoji: string) => void;
};

function gridColumns(element: HTMLElement | null): number {
    if (element === null) return DEFAULT_COLUMNS;
    try {
        const template = globalThis.getComputedStyle(element).gridTemplateColumns;
        const count = template.split(" ").filter((part) => part.trim() !== "").length;
        return count > 0 ? count : DEFAULT_COLUMNS;
    } catch {
        return DEFAULT_COLUMNS;
    }
}

export function EmojiPicker({ open, onOpenChange, onSelect }: EmojiPickerProps) {
    const { translate: t, locale } = useI18n();
    const { recents, pushRecent, tone, setTone } = useRecentEmojis();
    const [dataset, setDataset] = useState<EmojiDataset | null>(null);
    const [failed, setFailed] = useState(false);
    const [query, setQuery] = useState("");
    const [category, setCategory] = useState<Category>("recents");
    const [focusIndex, setFocusIndex] = useState(0);
    const [focusedEmoji, setFocusedEmoji] = useState<Emoji | null>(null);
    const search = useRef<HTMLInputElement | null>(null);
    const grid = useRef<HTMLDivElement | null>(null);

    useEffect(() => {
        if (!open) return;
        let active = true;
        setFailed(false);
        loadEmojiData()
            .then((loaded) => {
                if (!active) return;
                setDataset(loaded);
            })
            .catch(() => {
                if (active) setFailed(true);
            });
        return () => {
            active = false;
        };
    }, [open]);

    useEffect(() => {
        if (!open) return;
        setQuery("");
        setFocusIndex(0);
        setFocusedEmoji(null);
        const timer = globalThis.setTimeout(() => search.current?.focus(), 0);
        return () => globalThis.clearTimeout(timer);
    }, [open]);

    const supported = useMemo(() => {
        if (dataset === null) return null;
        return new Set(filterSupported(dataset.emojis).map((emoji) => emoji.hexcode));
    }, [dataset]);

    const labelByUnicode = useMemo(() => {
        const labels = new Map<string, string>();
        if (dataset === null) return labels;
        for (const emoji of dataset.emojis) {
            labels.set(emoji.unicode, emojiLabel(emoji, locale));
            for (const skin of emoji.skins) labels.set(skin.unicode, skinLabel(skin, locale));
        }
        return labels;
    }, [dataset, locale]);

    const entries: Array<{ key: string; unicode: string; label: string; emoji: Emoji | null }> =
        useMemo(() => {
            if (dataset === null) return [];
            if (query.trim() !== "") {
                return searchEmojis(dataset, query)
                    .filter((emoji) => supported?.has(emoji.hexcode) !== false)
                    .map((emoji) => ({
                        key: emoji.hexcode,
                        unicode: applySkinTone(emoji, tone),
                        label: emojiLabel(emoji, locale),
                        emoji,
                    }));
            }
            if (category === "recents") {
                return recents.map((unicode, index) => ({
                    key: `recent-${index}-${unicode}`,
                    unicode,
                    label: labelByUnicode.get(unicode) ?? unicode,
                    emoji: dataset.emojis.find((emoji) => emoji.unicode === unicode) ?? null,
                }));
            }
            return dataset.emojis
                .filter(
                    (emoji) =>
                        emoji.group === category && supported?.has(emoji.hexcode) !== false,
                )
                .map((emoji) => ({
                    key: emoji.hexcode,
                    unicode: applySkinTone(emoji, tone),
                    label: emojiLabel(emoji, locale),
                    emoji,
                }));
        }, [category, dataset, labelByUnicode, locale, query, recents, supported, tone]);

    const variants = focusedEmoji === null ? [] : mixedVariants(focusedEmoji);

    const insert = (unicode: string) => {
        pushRecent(unicode);
        onSelect(unicode);
        onOpenChange(false);
    };

    const focusCell = (index: number) => {
        if (entries.length === 0) return;
        const next = Math.max(0, Math.min(index, entries.length - 1));
        setFocusIndex(next);
        const buttons = grid.current?.querySelectorAll<HTMLButtonElement>(".poph-emoji__cell");
        buttons?.[next]?.focus();
    };

    const onGridKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
        if (entries.length === 0) return;
        const columns = gridColumns(grid.current);
        switch (event.key) {
            case "ArrowRight":
                event.preventDefault();
                focusCell(focusIndex + 1);
                break;
            case "ArrowLeft":
                event.preventDefault();
                focusCell(focusIndex - 1);
                break;
            case "ArrowDown":
                event.preventDefault();
                focusCell(focusIndex + columns);
                break;
            case "ArrowUp":
                event.preventDefault();
                focusCell(focusIndex - columns);
                break;
            case "Home":
                event.preventDefault();
                focusCell(0);
                break;
            case "End":
                event.preventDefault();
                focusCell(entries.length - 1);
                break;
            case "Escape":
                event.preventDefault();
                onOpenChange(false);
                break;
            default:
                break;
        }
    };

    const categoryTabs: Array<{ id: Category; label: string }> = dataset === null
        ? []
        : [
              { id: "recents", label: t("conversation.emojiRecents") },
              ...dataset.groups.map((group) => ({
                  id: group.order as Category,
                  label: locale === "pt-BR" ? group.labelPt : group.label,
              })),
          ];

    return (
        <SofaModal
            open={open}
            onOpenChange={onOpenChange}
            title={t("conversation.emojiPickerTitle")}
            description={t("conversation.emojiPickerDescription")}
            closeLabel={t("conversation.emojiClose")}
            size="md"
            initialFocus={search}
            className="poph-emoji-modal"
        >
            <div className="poph-emoji">
                <input
                    ref={search}
                    type="search"
                    className="poph-emoji__search"
                    value={query}
                    aria-label={t("conversation.emojiSearchLabel")}
                    placeholder={t("conversation.emojiSearchPlaceholder")}
                    onChange={(event) => {
                        setQuery(event.target.value);
                        setFocusIndex(0);
                    }}
                    onKeyDown={(event) => {
                        if (event.key === "ArrowDown") {
                            event.preventDefault();
                            focusCell(0);
                        }
                    }}
                />

                <div
                    className="poph-emoji__categories"
                    role="tablist"
                    aria-label={t("conversation.emojiCategoriesLabel")}
                >
                    {categoryTabs.map((tab, index) => (
                        <button
                            key={String(tab.id)}
                            type="button"
                            role="tab"
                            aria-selected={category === tab.id}
                            tabIndex={category === tab.id ? 0 : -1}
                            className={
                                category === tab.id
                                    ? "poph-emoji__category poph-emoji__category--active"
                                    : "poph-emoji__category"
                            }
                            onClick={() => {
                                setCategory(tab.id);
                                setQuery("");
                                setFocusIndex(0);
                                setFocusedEmoji(null);
                            }}
                            onKeyDown={(event) => {
                                if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") {
                                    return;
                                }
                                event.preventDefault();
                                const delta = event.key === "ArrowRight" ? 1 : -1;
                                const next =
                                    (index + delta + categoryTabs.length) % categoryTabs.length;
                                const target = event.currentTarget.parentElement?.querySelectorAll<
                                    HTMLButtonElement
                                >(".poph-emoji__category")[next];
                                target?.focus();
                                const nextCategory = categoryTabs[next]?.id;
                                if (nextCategory !== undefined) {
                                    setCategory(nextCategory);
                                    setQuery("");
                                    setFocusIndex(0);
                                }
                            }}
                        >
                            {tab.label}
                        </button>
                    ))}
                </div>

                {failed ? (
                    <p className="poph-emoji__empty" role="alert">
                        {t("conversation.emojiNoResults")}
                    </p>
                ) : dataset === null ? (
                    <p className="poph-emoji__empty">{t("conversation.emojiLoading")}</p>
                ) : entries.length === 0 ? (
                    <p className="poph-emoji__empty">{t("conversation.emojiNoResults")}</p>
                ) : (
                    <div
                        ref={grid}
                        className="poph-emoji__grid"
                        role="group"
                        aria-label={t("conversation.emojiGridLabel")}
                        onKeyDown={onGridKeyDown}
                    >
                        {entries.map((entry, index) => (
                            <button
                                key={entry.key}
                                type="button"
                                className="poph-emoji__cell"
                                aria-label={entry.label}
                                title={entry.label}
                                tabIndex={index === focusIndex ? 0 : -1}
                                onFocus={() => {
                                    setFocusIndex(index);
                                    setFocusedEmoji(entry.emoji);
                                }}
                                onClick={() => insert(entry.unicode)}
                            >
                                {entry.unicode}
                            </button>
                        ))}
                    </div>
                )}

                {variants.length > 0 && (
                    <div className="poph-emoji__variants">
                        <span className="poph-emoji__variants-label">
                            {t("conversation.emojiVariants")}
                        </span>
                        {variants.map((skin) => (
                            <button
                                key={skin.hexcode}
                                type="button"
                                className="poph-emoji__variant"
                                aria-label={skinLabel(skin, locale)}
                                title={skinLabel(skin, locale)}
                                onClick={() => insert(skin.unicode)}
                            >
                                {skin.unicode}
                            </button>
                        ))}
                    </div>
                )}

                <div
                    className="poph-emoji__tones"
                    role="radiogroup"
                    aria-label={t("conversation.emojiSkinTone")}
                >
                    {SKIN_KEYS.map((key, index) => (
                        <button
                            key={key}
                            type="button"
                            role="radio"
                            aria-checked={tone === index}
                            aria-label={t(key)}
                            title={t(key)}
                            className={
                                tone === index
                                    ? "poph-emoji__tone poph-emoji__tone--active"
                                    : "poph-emoji__tone"
                            }
                            onClick={() => setTone(index)}
                        >
                            {index === 0 ? "✋" : ["🏻", "🏼", "🏽", "🏾", "🏿"][index - 1]}
                        </button>
                    ))}
                </div>
            </div>
        </SofaModal>
    );
}
