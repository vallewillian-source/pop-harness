import { useCallback, useMemo } from "react";
import type { ContactList } from "./useContactList";

export function useContactSections({ letters, items, ensureRange }: ContactList) {
    const other = letters.find((entry) => entry.letter === "#" && entry.count > 0);
    const split = other?.offset ?? 0;
    const prefix = split > 0 ? other?.count ?? 0 : 0;

    const orderedLetters = useMemo(() => {
        if (!prefix) return letters;
        return letters
            .map((entry) => ({
                ...entry,
                offset: entry.letter === "#" ? 0 : entry.offset + prefix,
            }))
            .sort((a, b) => a.offset - b.offset);
    }, [letters, prefix]);

    const orderedItems = useMemo(
        () => prefix ? items.slice(split).concat(items.slice(0, split)) : items,
        [items, prefix, split],
    );

    const ensureOrderedRange = useCallback((start: number, end: number) => {
        if (start < prefix) ensureRange(split + start, split + Math.min(prefix, end));
        if (end > prefix) ensureRange(Math.max(0, start - prefix), end - prefix);
    }, [ensureRange, prefix, split]);

    return { letters: orderedLetters, items: orderedItems, ensureRange: ensureOrderedRange };
}
