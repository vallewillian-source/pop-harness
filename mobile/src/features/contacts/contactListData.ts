import { contactChannel } from "@console/contacts/contactOrigin";
import type { ContactItem, ContactLetter, ContactSource } from "@console/api/contacts";
import {
    buildContactIndex,
    clampItemOffset,
    rowAtY,
    stickyHeaderAtY,
    yForLetter,
    type ContactIndex,
    type StickyHeader,
} from "@console/contacts/contactIndex";

export const CONTACT_ROW_HEIGHT = 64;
export const CONTACT_SECTION_HEIGHT = 28;
export const CONTACT_INDEX_METRICS = {
    rowHeight: CONTACT_ROW_HEIGHT,
    sectionHeight: CONTACT_SECTION_HEIGHT,
} as const;
export const LETTER_INDEX_LETTERS: readonly string[] = "#ABCDEFGHIJKLMNOPQRSTUVWXYZ".split("");

export type ContactListRow =
    | {
          kind: "header";
          key: string;
          letter: string;
          count: number;
      }
    | {
          kind: "row";
          key: string;
          letter: string;
          itemOffset: number;
          contact: ContactItem | null;
      };

export type ContactListLayout = {
    rows: ContactListRow[];
    offsets: number[];
    totalHeight: number;
};

export function buildContactListIndex(letters: readonly ContactLetter[]): ContactIndex {
    const sections = letters.map(entry => ({ ...entry, letter: initial(entry.letter) }));
    return buildContactIndex(sections, CONTACT_INDEX_METRICS);
}

export function buildContactListLayout(
    index: ContactIndex,
    items: readonly (ContactItem | null)[],
): ContactListLayout {
    const rows: ContactListRow[] = [];
    const offsets: number[] = [];
    for (const section of index.sections) {
        rows.push({
            kind: "header",
            key: `header-${section.itemOffset}`,
            letter: section.letter,
            count: section.count,
        });
        offsets.push(section.yOffset);
        for (let position = 0; position < section.count; position += 1) {
            const itemOffset = section.itemOffset + position;
            const contact = items[itemOffset] ?? null;
            rows.push({
                kind: "row",
                key: contact === null ? `placeholder-${itemOffset}` : contact.id,
                letter: section.letter,
                itemOffset,
                contact,
            });
            offsets.push(
                section.yOffset + index.sectionHeight + position * index.rowHeight,
            );
        }
    }
    return { rows, offsets, totalHeight: index.totalHeight };
}

export function contactRowHeight(row: ContactListRow | undefined): number {
    return row?.kind === "header" ? CONTACT_SECTION_HEIGHT : CONTACT_ROW_HEIGHT;
}

export function contactFlatIndexAtY(layout: ContactListLayout, y: number): number {
    if (layout.offsets.length === 0) return 0;
    let low = 0;
    let high = layout.offsets.length - 1;
    let found = 0;
    while (low <= high) {
        const mid = Math.floor((low + high) / 2);
        const offset = layout.offsets[mid] ?? 0;
        if (offset <= y) {
            found = mid;
            low = mid + 1;
        } else {
            high = mid - 1;
        }
    }
    return found;
}

export function contactItemOffsetAtY(index: ContactIndex, y: number): number {
    if (index.totalItems <= 0) return 0;
    const position = rowAtY(index, y);
    if (position === null) {
        return y < 0 ? 0 : clampItemOffset(index, index.totalItems - 1);
    }
    if (position.kind === "header") return position.section.itemOffset;
    return position.itemOffset;
}

export function contactLetterOffset(index: ContactIndex, letter: string): number | null {
    return yForLetter(index, letter);
}

export function contactStickyAt(index: ContactIndex, y: number): StickyHeader | null {
    return stickyHeaderAtY(index, y);
}

function initial(value: string): string {
    const letter = value.trim().normalize("NFD").charAt(0).toUpperCase();
    return /^[A-Z]$/.test(letter) ? letter : "#";
}

export function letterCountMap(letters: readonly ContactLetter[]): Map<string, number> {
    const counts = new Map<string, number>();
    for (const entry of letters) {
        const letter = initial(entry.letter);
        counts.set(letter, (counts.get(letter) ?? 0) + Math.max(0, entry.count));
    }
    return counts;
}

export function sourceChannel(source: ContactSource, t: Parameters<typeof contactChannel>[1]) {
    const label = source.personal ? t("contacts.personalOption") : source.label.trim();
    return contactChannel({
        kind: source.kind,
        label,
        identifier: source.primary_identifier,
        ownerType: source.owner_kind === "agent" ? "assistant" : source.owner_kind === "member" ? "user" : null,
        ownerName: source.owner_display_name,
        connectionState: source.status === "active" ? source.connection_state : "disconnected",
    }, t);
}

export type OriginSummaryOptions = {
    personalLabel: string;
    selectedPersonal?: boolean;
    sources?: readonly ContactSource[];
};

export function visibleOrigins(
    item: Pick<ContactItem, "origins">,
    options: OriginSummaryOptions,
) {
    if (options.selectedPersonal) return [{ kind: "whatsapp", label: options.personalLabel }];
    return item.origins.map(({ kind, label, integration_id }) => {
        if (!options.sources) return { kind };
        const source = options.sources.find(candidate => candidate.integration_id === integration_id);
        return { kind, label: source?.personal ? options.personalLabel : label };
    });
}

export function isUnnamed(item: ContactItem): boolean {
    const name = item.name.trim();
    return !name || (/^[0-9 +().-]+$/.test(name) && /[0-9]/.test(name));
}

export type ContactsListSnapshot = {
    integrationId: string | null;
    query: string;
    scrollY: number;
};

const snapshots = new Map<string, ContactsListSnapshot>();

export function readContactsListSnapshot(orgId: string): ContactsListSnapshot | null {
    const snapshot = snapshots.get(orgId);
    return snapshot === undefined ? null : { ...snapshot };
}

export function writeContactsListSnapshot(
    orgId: string,
    snapshot: ContactsListSnapshot,
): void {
    if (orgId === "") return;
    snapshots.set(orgId, { ...snapshot });
}

export function resetContactsListSnapshots(): void {
    snapshots.clear();
}
