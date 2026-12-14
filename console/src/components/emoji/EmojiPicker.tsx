import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type UIEvent } from "react";
import { IconChevronDown, IconClose, IconSearch, SofaModal } from "@sofacoding/sofa-ui";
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
const TONE_GLYPHS = ["✋", "✋🏻", "✋🏼", "✋🏽", "✋🏾", "✋🏿"];
const CATEGORY_GLYPHS: Record<string, string> = {
    recents: "🕒",
    "0": "😀",
    "1": "👋",
    "3": "🐶",
    "4": "🍎",
    "5": "🚗",
    "6": "⚽",
    "7": "💡",
    "8": "❤️",
    "9": "🚩",
};

type Category = "recents" | number;
type SectionId = Category | "results";

type Entry = {
    key: string;
    unicode: string;
    label: string;
    emoji: Emoji | null;
};

type Section = {
    id: SectionId;
    label: string;
    entries: Entry[];
};

export type EmojiPickerProps = {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    onSelect: (emoji: string) => void;
    selected?: string;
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

function reducedMotion(): boolean {
    try {
        return globalThis.matchMedia("(prefers-reduced-motion: reduce)").matches;
    } catch {
        return false;
    }
}

function scrollIntoViewGuarded(element: HTMLElement | null | undefined, smooth: boolean): void {
    if (element === null || element === undefined) return;
    if (typeof element.scrollIntoView !== "function") return;
    try {
        element.scrollIntoView({ behavior: smooth ? "smooth" : "auto", block: "nearest", inline: "nearest" });
    } catch {
        return;
    }
}

export function EmojiPicker({ open, onOpenChange, onSelect, selected }: EmojiPickerProps) {
    const { translate: t, locale } = useI18n();
    const { recents, pushRecent, tone, setTone } = useRecentEmojis();
    const [dataset, setDataset] = useState<EmojiDataset | null>(null);
    const [failed, setFailed] = useState(false);
    const [retryNonce, setRetryNonce] = useState(0);
    const [query, setQuery] = useState("");
    const [activeCategory, setActiveCategory] = useState<SectionId>("recents");
    const [focusIndex, setFocusIndex] = useState(0);
    const [hoverIndex, setHoverIndex] = useState<number | null>(null);
    const [toneOpen, setToneOpen] = useState(false);
    const [extraMounted, setExtraMounted] = useState<SectionId[]>([]);
    const [pendingFocus, setPendingFocus] = useState<number | null>(null);
    const search = useRef<HTMLInputElement | null>(null);
    const scrollArea = useRef<HTMLDivElement | null>(null);
    const rail = useRef<HTMLDivElement | null>(null);
    const sections = useRef(new Map<SectionId, HTMLElement>());
    const toneChip = useRef<HTMLButtonElement | null>(null);
    const tonePop = useRef<HTMLDivElement | null>(null);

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
    }, [open, retryNonce]);

    useEffect(() => {
        if (!open) return;
        setQuery("");
        setFocusIndex(0);
        setHoverIndex(null);
        setToneOpen(false);
        setExtraMounted([]);
        setPendingFocus(null);
        setActiveCategory("recents");
        const timer = globalThis.setTimeout(() => search.current?.focus(), 0);
        return () => globalThis.clearTimeout(timer);
    }, [open]);

    useEffect(() => {
        if (!toneOpen) return;
        const onPointerDown = (event: MouseEvent) => {
            const target = event.target as Node | null;
            if (target === null) return;
            if (tonePop.current?.contains(target)) return;
            if (toneChip.current?.contains(target)) return;
            setToneOpen(false);
        };
        document.addEventListener("mousedown", onPointerDown);
        return () => document.removeEventListener("mousedown", onPointerDown);
    }, [toneOpen]);

    const supported = useMemo(() => {
        if (dataset === null) return null;
        return new Set(filterSupported(dataset.emojis).map((emoji) => emoji.hexcode));
    }, [dataset]);

    const baseByUnicode = useMemo(() => {
        const map = new Map<string, Emoji>();
        if (dataset === null) return map;
        for (const emoji of dataset.emojis) {
            map.set(emoji.unicode, emoji);
            for (const skin of emoji.skins) map.set(skin.unicode, emoji);
        }
        return map;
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

    const searching = query.trim() !== "";

    const visibleSections: Section[] = useMemo(() => {
        if (dataset === null) return [];
        if (searching) {
            const entries = searchEmojis(dataset, query)
                .filter((emoji) => supported?.has(emoji.hexcode) !== false)
                .map((emoji) => ({
                    key: emoji.hexcode,
                    unicode: applySkinTone(emoji, tone),
                    label: emojiLabel(emoji, locale),
                    emoji,
                }));
            return [{ id: "results", label: t("conversation.emojiSearchResults"), entries }];
        }
        const result: Section[] = [];
        const recentEntries = recents
            .map((unicode, index) => {
                const emoji = baseByUnicode.get(unicode) ?? null;
                const supportedEntry = emoji === null || supported?.has(emoji.hexcode) !== false;
                if (!supportedEntry) return null;
                return {
                    key: `recent-${index}-${unicode}`,
                    unicode,
                    label: labelByUnicode.get(unicode) ?? unicode,
                    emoji,
                };
            })
            .filter((entry): entry is Entry => entry !== null);
        if (recentEntries.length > 0) {
            result.push({ id: "recents", label: t("conversation.emojiRecents"), entries: recentEntries });
        }
        for (const group of dataset.groups) {
            const entries = dataset.emojis
                .filter(
                    (emoji) =>
                        emoji.group === group.order && supported?.has(emoji.hexcode) !== false,
                )
                .map((emoji) => ({
                    key: emoji.hexcode,
                    unicode: applySkinTone(emoji, tone),
                    label: emojiLabel(emoji, locale),
                    emoji,
                }));
            if (entries.length > 0) {
                result.push({
                    id: group.order as SectionId,
                    label: locale === "pt-BR" ? group.labelPt : group.label,
                    entries,
                });
            }
        }
        return result;
    }, [baseByUnicode, dataset, labelByUnicode, locale, query, recents, searching, supported, t, tone]);

    const flatEntries = useMemo(
        () => visibleSections.flatMap((section) => section.entries),
        [visibleSections],
    );

    const previewEntry =
        (hoverIndex !== null ? flatEntries[hoverIndex] : undefined) ??
        flatEntries[focusIndex] ??
        flatEntries[0] ??
        null;

    const variants =
        previewEntry?.emoji === null || previewEntry?.emoji === undefined
            ? []
            : mixedVariants(previewEntry.emoji);

    useEffect(() => {
        if (focusIndex < flatEntries.length) return;
        setFocusIndex(0);
    }, [flatEntries.length, focusIndex]);

    useEffect(() => {
        if (pendingFocus === null || dataset === null) return;
        const target = scrollArea.current?.querySelector<HTMLElement>(
            `[data-flat-index="${String(pendingFocus)}"]`,
        );
        if (target === undefined || target === null) return;
        target.focus();
        scrollIntoViewGuarded(target, false);
        setPendingFocus(null);
    }, [dataset, pendingFocus, visibleSections]);

    useEffect(() => {
        if (searching) return;
        const current = rail.current?.querySelectorAll<HTMLButtonElement>(".poph-emoji__category");
        const tabs = current === undefined || current === null ? [] : Array.from(current);
        const active = tabs.find((tab) => tab.dataset.category === String(activeCategory));
        scrollIntoViewGuarded(active, !reducedMotion());
    }, [activeCategory, searching, visibleSections]);

    const insert = (unicode: string) => {
        pushRecent(unicode);
        onSelect(unicode);
        onOpenChange(false);
    };

    const sectionOfIndex = (index: number): SectionId | null => {
        let offset = 0;
        for (const section of visibleSections) {
            if (index < offset + section.entries.length) return section.id;
            offset += section.entries.length;
        }
        return null;
    };

    const focusCell = (index: number) => {
        if (flatEntries.length === 0) return;
        const next = Math.max(0, Math.min(index, flatEntries.length - 1));
        setFocusIndex(next);
        setHoverIndex(null);
        const sectionId = sectionOfIndex(next);
        if (sectionId !== null && sectionId !== "results") {
            setExtraMounted((previous) =>
                previous.includes(sectionId) ? previous : [...previous, sectionId],
            );
        }
        const target = scrollArea.current?.querySelector<HTMLElement>(
            `[data-flat-index="${String(next)}"]`,
        );
        if (target === undefined || target === null) {
            setPendingFocus(next);
            return;
        }
        target.focus();
        scrollIntoViewGuarded(target, false);
    };

    const firstIndexOfSection = (id: SectionId): number => {
        let offset = 0;
        for (const section of visibleSections) {
            if (section.id === id) return offset;
            offset += section.entries.length;
        }
        return 0;
    };

    const goToSection = (id: SectionId) => {
        setActiveCategory(id);
        setFocusIndex(firstIndexOfSection(id));
        const element = sections.current.get(id);
        if (element !== null && element !== undefined && typeof element.scrollIntoView === "function") {
            try {
                element.scrollIntoView({ behavior: reducedMotion() ? "auto" : "smooth", block: "start" });
            } catch {
                return;
            }
        }
    };

    const onScroll = (event: UIEvent<HTMLDivElement>) => {
        if (searching) return;
        const area = event.currentTarget;
        if (area.scrollHeight <= area.clientHeight) return;
        const threshold = area.scrollTop + 96;
        let current: SectionId | null = null;
        for (const section of visibleSections) {
            const element = sections.current.get(section.id);
            if (element === undefined) continue;
            if (element.offsetTop <= threshold) current = section.id;
        }
        if (current !== null && current !== activeCategory) setActiveCategory(current);
    };

    const onGridKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
        if (event.key === "Escape") {
            event.preventDefault();
            if (toneOpen) {
                setToneOpen(false);
                toneChip.current?.focus();
                return;
            }
            onOpenChange(false);
            return;
        }
        if (flatEntries.length === 0) return;
        const firstGrid = scrollArea.current?.querySelector<HTMLElement>(".poph-emoji__grid");
        const columns = gridColumns(firstGrid ?? null);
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
                focusCell(flatEntries.length - 1);
                break;
            default:
                break;
        }
    };

    const clearSearch = () => {
        setQuery("");
        setFocusIndex(0);
        setHoverIndex(null);
        setActiveCategory("recents");
        search.current?.focus();
    };

    const categoryTabs = visibleSections.filter((section) => section.id !== "results");
    const mountedIds: SectionId[] = (() => {
        if (searching) return visibleSections.map((section) => section.id);
        const ids = categoryTabs.map((section) => section.id);
        const activePosition = ids.indexOf(activeCategory as SectionId);
        const windowIds = ids.filter(
            (_, position) =>
                activePosition >= 0 &&
                position >= activePosition - 1 &&
                position <= activePosition + 1,
        );
        return Array.from(new Set([...windowIds, ...extraMounted]));
    })();
    const toneGlyph = TONE_GLYPHS[tone] ?? TONE_GLYPHS[0]!;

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
                <div className="poph-emoji__searchwrap">
                    <IconSearch size={16} className="poph-emoji__search-icon" aria-hidden="true" />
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
                            setHoverIndex(null);
                        }}
                        onKeyDown={(event) => {
                            if (event.key === "ArrowDown") {
                                event.preventDefault();
                                focusCell(0);
                            }
                            if (event.key === "Escape" && query !== "") {
                                event.preventDefault();
                                clearSearch();
                            }
                        }}
                    />
                    {query !== "" && (
                        <button
                            type="button"
                            className="poph-emoji__clear"
                            aria-label={t("conversation.emojiClearSearch")}
                            title={t("conversation.emojiClearSearch")}
                            onClick={clearSearch}
                        >
                            <IconClose size={14} aria-hidden="true" />
                        </button>
                    )}
                </div>

                {!searching && categoryTabs.length > 0 && (
                    <div
                        ref={rail}
                        className="poph-emoji__categories"
                        role="tablist"
                        aria-label={t("conversation.emojiCategoriesLabel")}
                    >
                        {categoryTabs.map((tab, index) => {
                            const glyph =
                                CATEGORY_GLYPHS[String(tab.id)] ?? tab.entries[0]?.unicode ?? "";
                            const active = activeCategory === tab.id;
                            return (
                                <button
                                    key={String(tab.id)}
                                    type="button"
                                    role="tab"
                                    data-category={String(tab.id)}
                                    aria-selected={active}
                                    aria-label={tab.label}
                                    title={tab.label}
                                    tabIndex={active ? 0 : -1}
                                    className={
                                        active
                                            ? "poph-emoji__category poph-emoji__category--active"
                                            : "poph-emoji__category"
                                    }
                                    onClick={() => goToSection(tab.id)}
                                    onKeyDown={(event) => {
                                        if (event.key === "ArrowDown") {
                                            event.preventDefault();
                                            focusCell(firstIndexOfSection(tab.id));
                                            return;
                                        }
                                        if (
                                            event.key !== "ArrowRight" &&
                                            event.key !== "ArrowLeft" &&
                                            event.key !== "Home" &&
                                            event.key !== "End"
                                        ) {
                                            return;
                                        }
                                        event.preventDefault();
                                        let next = index;
                                        if (event.key === "ArrowRight") {
                                            next = (index + 1) % categoryTabs.length;
                                        } else if (event.key === "ArrowLeft") {
                                            next =
                                                (index - 1 + categoryTabs.length) %
                                                categoryTabs.length;
                                        } else if (event.key === "Home") {
                                            next = 0;
                                        } else {
                                            next = categoryTabs.length - 1;
                                        }
                                        const targetId = categoryTabs[next]?.id;
                                        if (targetId === undefined) return;
                                        const buttons =
                                            rail.current?.querySelectorAll<HTMLButtonElement>(
                                                ".poph-emoji__category",
                                            );
                                        buttons?.[next]?.focus();
                                        goToSection(targetId);
                                    }}
                                >
                                    <span className="poph-emoji__category-glyph" aria-hidden="true">
                                        {glyph}
                                    </span>
                                </button>
                            );
                        })}
                    </div>
                )}

                {failed ? (
                    <div className="poph-emoji__state" role="alert">
                        <p className="poph-emoji__state-text">{t("conversation.emojiLoadError")}</p>
                        <button
                            type="button"
                            className="poph-emoji__state-action"
                            onClick={() => {
                                setFailed(false);
                                setRetryNonce((value) => value + 1);
                            }}
                        >
                            {t("conversation.emojiRetry")}
                        </button>
                    </div>
                ) : dataset === null ? (
                    <div className="poph-emoji__scroll" aria-busy="true">
                        <p className="poph-emoji__sr-only" role="status">
                            {t("conversation.emojiLoading")}
                        </p>
                        <div className="poph-emoji__skeleton" aria-hidden="true">
                            {Array.from({ length: 48 }, (_, index) => (
                                <span key={index} className="poph-emoji__skeleton-cell" />
                            ))}
                        </div>
                    </div>
                ) : searching && flatEntries.length === 0 ? (
                    <div className="poph-emoji__state" role="status">
                        <p className="poph-emoji__state-text">{t("conversation.emojiNoResults")}</p>
                        <button
                            type="button"
                            className="poph-emoji__state-action"
                            onClick={clearSearch}
                        >
                            {t("conversation.emojiClearSearch")}
                        </button>
                    </div>
                ) : (
                    <div
                        ref={scrollArea}
                        className="poph-emoji__scroll"
                        onKeyDown={onGridKeyDown}
                        onScroll={onScroll}
                        onMouseLeave={() => setHoverIndex(null)}
                    >
                        {visibleSections.map((section) => (
                            <section
                                key={String(section.id)}
                                className="poph-emoji__section"
                                data-category={String(section.id)}
                                aria-label={section.label}
                                ref={(element) => {
                                    if (element === null) {
                                        sections.current.delete(section.id);
                                    } else {
                                        sections.current.set(section.id, element);
                                    }
                                }}
                            >
                                <h3 className="poph-emoji__section-title">
                                    <span>{section.label}</span>
                                    {section.id === "results" && (
                                        <span className="poph-emoji__section-count">
                                            {section.entries.length}
                                        </span>
                                    )}
                                </h3>
                                {mountedIds.includes(section.id) ? (
                                <div
                                    className="poph-emoji__grid"
                                    role="group"
                                    aria-label={
                                        section.id === "results"
                                            ? t("conversation.emojiGridLabel")
                                            : section.label
                                    }
                                >
                                    {section.entries.map((entry, entryIndex) => {
                                        const cellIndex =
                                            firstIndexOfSection(section.id) + entryIndex;
                                        const isSelected =
                                            selected !== undefined && entry.unicode === selected;
                                        return (
                                            <button
                                                key={entry.key}
                                                type="button"
                                                className={
                                                    isSelected
                                                        ? "poph-emoji__cell poph-emoji__cell--selected"
                                                        : "poph-emoji__cell"
                                                }
                                                aria-label={entry.label}
                                                aria-pressed={
                                                    selected === undefined ? undefined : isSelected
                                                }
                                                title={entry.label}
                                                data-flat-index={cellIndex}
                                                tabIndex={cellIndex === focusIndex ? 0 : -1}
                                                onFocus={() => {
                                                    setFocusIndex(cellIndex);
                                                    setHoverIndex(null);
                                                }}
                                                onMouseEnter={() => setHoverIndex(cellIndex)}
                                                onClick={() => insert(entry.unicode)}
                                            >
                                                <span className="poph-emoji__cell-glyph">
                                                    {entry.unicode}
                                                </span>
                                            </button>
                                        );
                                    })}
                                </div>
                                ) : (
                                    <div
                                        className="poph-emoji__placeholder"
                                        aria-hidden="true"
                                        style={{
                                            minHeight: `${Math.ceil(section.entries.length / 8) * 48 + 44}px`,
                                        }}
                                    />
                                )}
                            </section>
                        ))}
                    </div>
                )}

                {variants.length > 0 && (
                    <div className="poph-emoji__variants">
                        <span className="poph-emoji__variants-label">
                            {t("conversation.emojiVariants")}
                        </span>
                        {variants.map((skin) => {
                            const variantSelected =
                                selected !== undefined && skin.unicode === selected;
                            return (
                                <button
                                    key={skin.hexcode}
                                    type="button"
                                    className={
                                        variantSelected
                                            ? "poph-emoji__variant poph-emoji__variant--selected"
                                            : "poph-emoji__variant"
                                    }
                                    aria-label={skinLabel(skin, locale)}
                                    aria-pressed={
                                        selected === undefined ? undefined : variantSelected
                                    }
                                    title={skinLabel(skin, locale)}
                                    onClick={() => insert(skin.unicode)}
                                >
                                    {skin.unicode}
                                </button>
                            );
                        })}
                    </div>
                )}

                <div className="poph-emoji__footer">
                    <div className="poph-emoji__preview">
                        {previewEntry !== null ? (
                            <>
                                <span className="poph-emoji__preview-glyph" aria-hidden="true">
                                    {previewEntry.unicode}
                                </span>
                                <span className="poph-emoji__preview-text">
                                    <span className="poph-emoji__preview-name">
                                        {previewEntry.label}
                                    </span>
                                    {previewEntry.emoji !== null &&
                                        previewEntry.emoji.shortcode !== "" && (
                                            <span className="poph-emoji__preview-code">
                                                :{previewEntry.emoji.shortcode}:
                                            </span>
                                        )}
                                </span>
                            </>
                        ) : (
                            <span className="poph-emoji__preview-hint">
                                {t("conversation.emojiPickerDescription")}
                            </span>
                        )}
                    </div>
                    <div className="poph-emoji__tonewrap">
                        <button
                            ref={toneChip}
                            type="button"
                            className="poph-emoji__tonechip"
                            aria-label={t("conversation.emojiToneButton", {
                                tone: t(SKIN_KEYS[tone] ?? SKIN_KEYS[0]),
                            })}
                            title={t("conversation.emojiSkinTone")}
                            aria-haspopup="true"
                            aria-expanded={toneOpen}
                            aria-pressed={toneOpen}
                            onClick={() => setToneOpen((value) => !value)}
                            onKeyDown={(event) => {
                                if (event.key === "Escape" && toneOpen) {
                                    event.preventDefault();
                                    setToneOpen(false);
                                }
                            }}
                        >
                            <span className="poph-emoji__tonechip-glyph" aria-hidden="true">
                                {toneGlyph}
                            </span>
                            <IconChevronDown size={14} aria-hidden="true" />
                        </button>
                        {toneOpen && (
                            <div
                                ref={tonePop}
                                className="poph-emoji__tonepop"
                                role="group"
                                aria-label={t("conversation.emojiSkinTone")}
                                onKeyDown={(event) => {
                                    if (event.key === "Escape") {
                                        event.preventDefault();
                                        setToneOpen(false);
                                        toneChip.current?.focus();
                                    }
                                }}
                            >
                                {SKIN_KEYS.map((key, index) => (
                                    <button
                                        key={key}
                                        type="button"
                                        aria-pressed={tone === index}
                                        aria-label={t(key)}
                                        className={
                                            tone === index
                                                ? "poph-emoji__toneopt poph-emoji__toneopt--active"
                                                : "poph-emoji__toneopt"
                                        }
                                        onClick={() => {
                                            setTone(index);
                                            setToneOpen(false);
                                            toneChip.current?.focus();
                                        }}
                                    >
                                        <span className="poph-emoji__toneopt-glyph" aria-hidden="true">
                                            {TONE_GLYPHS[index]}
                                        </span>
                                        <span className="poph-emoji__toneopt-label">{t(key)}</span>
                                    </button>
                                ))}
                            </div>
                        )}
                    </div>
                </div>
            </div>
        </SofaModal>
    );
}
