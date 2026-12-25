export type ContactLetterRef = {
    letter: string;
    count: number;
    offset: number;
};

export type ContactIndexMetrics = {
    rowHeight: number;
    sectionHeight: number;
};

export type ContactIndexSection = {
    letter: string;
    count: number;
    itemOffset: number;
    yOffset: number;
    height: number;
};

export type ContactIndex = {
    sections: ContactIndexSection[];
    totalItems: number;
    totalHeight: number;
    rowHeight: number;
    sectionHeight: number;
};

export type ContactRowPosition =
    | { kind: "header"; letter: string; section: ContactIndexSection }
    | { kind: "row"; letter: string; section: ContactIndexSection; itemOffset: number };

export function buildContactIndex(letters: readonly ContactLetterRef[], metrics: ContactIndexMetrics): ContactIndex {
    const rowHeight = Math.max(1, metrics.rowHeight);
    const sectionHeight = Math.max(0, metrics.sectionHeight);
    const present = letters
        .filter((entry) => entry.count > 0)
        .slice()
        .sort((left, right) => {
            if (left.offset !== right.offset) return left.offset - right.offset;
            if (left.letter === right.letter) return 0;
            if (left.letter === "#") return 1;
            if (right.letter === "#") return -1;
            return left.letter < right.letter ? -1 : 1;
        });
    const sections: ContactIndexSection[] = [];
    let itemOffset = 0;
    let yOffset = 0;
    for (const entry of present) {
        const height = sectionHeight + entry.count * rowHeight;
        sections.push({
            letter: entry.letter,
            count: entry.count,
            itemOffset: entry.offset,
            yOffset,
            height,
        });
        itemOffset = entry.offset + entry.count;
        yOffset += height;
    }
    return {
        sections,
        totalItems: sections.length === 0 ? 0 : itemOffset,
        totalHeight: yOffset,
        rowHeight,
        sectionHeight,
    };
}

function sectionIndexForItem(index: ContactIndex, itemOffset: number): number {
    const sections = index.sections;
    if (sections.length === 0 || itemOffset < 0) return -1;
    let low = 0;
    let high = sections.length - 1;
    let found = -1;
    while (low <= high) {
        const mid = Math.floor((low + high) / 2);
        const section = sections[mid];
        if (section === undefined) break;
        if (itemOffset < section.itemOffset) {
            high = mid - 1;
        } else if (itemOffset >= section.itemOffset + section.count) {
            low = mid + 1;
        } else {
            found = mid;
            break;
        }
    }
    return found;
}

export function sectionForItemOffset(index: ContactIndex, itemOffset: number): ContactIndexSection | null {
    const position = sectionIndexForItem(index, itemOffset);
    if (position < 0) return null;
    return index.sections[position] ?? null;
}

export function sectionYForItemOffset(index: ContactIndex, itemOffset: number): number | null {
    const section = sectionForItemOffset(index, itemOffset);
    if (section === null) return null;
    return section.yOffset + index.sectionHeight + (itemOffset - section.itemOffset) * index.rowHeight;
}

export function yForLetter(index: ContactIndex, letter: string): number | null {
    const section = index.sections.find((candidate) => candidate.letter === letter);
    return section === undefined ? null : section.yOffset;
}

export function sectionForLetter(index: ContactIndex, letter: string): ContactIndexSection | null {
    return index.sections.find((candidate) => candidate.letter === letter) ?? null;
}

function sectionIndexForY(index: ContactIndex, y: number): number {
    const sections = index.sections;
    if (sections.length === 0 || y < 0) return -1;
    let low = 0;
    let high = sections.length - 1;
    let found = -1;
    while (low <= high) {
        const mid = Math.floor((low + high) / 2);
        const section = sections[mid];
        if (section === undefined) break;
        if (y < section.yOffset) {
            high = mid - 1;
        } else {
            found = mid;
            low = mid + 1;
        }
    }
    return found;
}

export function sectionAtY(index: ContactIndex, y: number): ContactIndexSection | null {
    const position = sectionIndexForY(index, y);
    if (position < 0) return null;
    return index.sections[position] ?? null;
}

export function rowAtY(index: ContactIndex, y: number): ContactRowPosition | null {
    const section = sectionAtY(index, y);
    if (section === null) return null;
    const within = y - section.yOffset;
    if (within < index.sectionHeight) {
        return { kind: "header", letter: section.letter, section };
    }
    const row = Math.floor((within - index.sectionHeight) / index.rowHeight);
    if (row < 0 || row >= section.count) return null;
    return { kind: "row", letter: section.letter, section, itemOffset: section.itemOffset + row };
}

export type StickyHeader = {
    letter: string;
    section: ContactIndexSection;
    pushY: number;
};

export function stickyHeaderAtY(index: ContactIndex, y: number): StickyHeader | null {
    const position = sectionIndexForY(index, y);
    if (position < 0) return null;
    const section = index.sections[position];
    if (section === undefined) return null;
    const next = index.sections[position + 1];
    let pushY = 0;
    if (next !== undefined && index.sectionHeight > 0) {
        const gap = next.yOffset - y;
        if (gap < index.sectionHeight) pushY = gap - index.sectionHeight;
    }
    return { letter: section.letter, section, pushY };
}

export function pageOffsetForItem(itemOffset: number, pageSize: number): number {
    const size = Math.max(1, Math.floor(pageSize));
    if (itemOffset <= 0) return 0;
    return Math.floor(itemOffset / size) * size;
}

export function pagesForItemRange(startItem: number, endItemExclusive: number, pageSize: number): number[] {
    const size = Math.max(1, Math.floor(pageSize));
    const start = Math.max(0, Math.floor(startItem));
    const end = Math.max(start, Math.floor(endItemExclusive));
    if (end <= start) return [];
    const offsets: number[] = [];
    for (let offset = pageOffsetForItem(start, size); offset < end; offset += size) {
        offsets.push(offset);
    }
    return offsets;
}

export function clampItemOffset(index: ContactIndex, itemOffset: number): number {
    if (index.totalItems <= 0) return 0;
    if (itemOffset < 0) return 0;
    if (itemOffset >= index.totalItems) return index.totalItems - 1;
    return itemOffset;
}
