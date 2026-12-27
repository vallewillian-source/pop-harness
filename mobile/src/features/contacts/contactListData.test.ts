import type { ContactLetter, ContactSource } from "@console/api/contacts";
import {
    CONTACT_ROW_HEIGHT,
    CONTACT_SECTION_HEIGHT,
    LETTER_INDEX_LETTERS,
    buildContactListIndex,
    buildContactListLayout,
    contactFlatIndexAtY,
    contactItemOffsetAtY,
    contactLetterOffset,
    contactRowHeight,
    contactStickyAt,
    letterCountMap,
    visibleOrigins,
    readContactsListSnapshot,
    resetContactsListSnapshots,
    writeContactsListSnapshot,
} from "./contactListData";

function fictionalLetters(total: number): ContactLetter[] {
    const base = Math.floor(total / LETTER_INDEX_LETTERS.length);
    let rest = total - base * LETTER_INDEX_LETTERS.length;
    const letters: ContactLetter[] = [];
    let offset = 0;
    for (const letter of "ABCDEFGHIJKLMNOPQRSTUVWXYZ#") {
        const count = base + (rest > 0 ? 1 : 0);
        if (rest > 0) rest -= 1;
        letters.push({ letter, count, offset });
        offset += count;
    }
    return letters;
}

function contact(index: number) {
    return {
        id: `ct_${index}`,
        name: `Contact ${index}`,
        letter: "C",
        phone: "5511900000000",
        avatar_version: null,
        origins: [
            { integration_id: "int_shop", label: "Shop", kind: "whatsapp" },
            { integration_id: "int_second", label: "Second", kind: "whatsapp" },
        ],
        last_contact_at: 1700000000000 - index,
    };
}

describe("contact list layout", () => {
    it("lays out 10,000 fictional contacts with fixed heights and offsets", () => {
        const letters = fictionalLetters(10_000);
        const index = buildContactListIndex(letters);
        const items = Array.from({ length: 10_000 }, (_, position) => contact(position));
        const layout = buildContactListLayout(index, items);
        expect(layout.rows).toHaveLength(10_000 + 27);
        expect(layout.offsets).toHaveLength(10_000 + 27);
        expect(layout.totalHeight).toBe(27 * CONTACT_SECTION_HEIGHT + 10_000 * CONTACT_ROW_HEIGHT);
        expect(layout.rows[0]).toMatchObject({ kind: "header", letter: "A", count: 371 });
        expect(layout.rows[1]).toMatchObject({ kind: "row", itemOffset: 0, letter: "A" });
        expect(layout.offsets[0]).toBe(0);
        expect(layout.offsets[1]).toBe(CONTACT_SECTION_HEIGHT);
        expect(layout.offsets[2]).toBe(CONTACT_SECTION_HEIGHT + CONTACT_ROW_HEIGHT);
        const bStart = layout.rows.findIndex(
            (row) => row.kind === "header" && row.letter === "B",
        );
        expect(layout.offsets[bStart]).toBe(28 + 371 * 64);
        expect(contactRowHeight(layout.rows[0])).toBe(28);
        expect(contactRowHeight(layout.rows[1])).toBe(64);
        const last = layout.rows[layout.rows.length - 1];
        expect(last?.kind).toBe("row");
        if (last?.kind === "row") expect(last.itemOffset).toBe(9_999);
        expect(contactFlatIndexAtY(layout, 0)).toBe(0);
        expect(contactFlatIndexAtY(layout, 27)).toBe(0);
        expect(contactFlatIndexAtY(layout, 28)).toBe(1);
        expect(contactFlatIndexAtY(layout, layout.totalHeight + 50)).toBe(
            layout.rows.length - 1,
        );
    });

    it("keeps placeholders for pages that are not loaded yet", () => {
        const index = buildContactListIndex([{ letter: "A", count: 250, offset: 0 }]);
        const items: Array<ReturnType<typeof contact> | null> = Array.from(
            { length: 250 },
            () => null,
        );
        items[0] = contact(0);
        const layout = buildContactListLayout(index, items);
        expect(layout.rows).toHaveLength(251);
        expect(layout.rows[1]).toMatchObject({ kind: "row", itemOffset: 0 });
        expect(layout.rows[2]).toMatchObject({ kind: "row", itemOffset: 1, contact: null });
        expect(layout.rows[2]?.key).toBe("placeholder-1");
    });

    it("maps scroll positions to item offsets, letters and the sticky header", () => {
        const index = buildContactListIndex([
            { letter: "A", count: 2, offset: 0 },
            { letter: "B", count: 1, offset: 2 },
        ]);
        expect(contactItemOffsetAtY(index, 0)).toBe(0);
        expect(contactItemOffsetAtY(index, 28)).toBe(0);
        expect(contactItemOffsetAtY(index, 28 + 64)).toBe(1);
        expect(contactItemOffsetAtY(index, -10)).toBe(0);
        expect(contactItemOffsetAtY(index, 10_000)).toBe(2);
        expect(contactItemOffsetAtY(buildContactListIndex([]), 50)).toBe(0);
        expect(contactLetterOffset(index, "B")).toBe(28 + 2 * 64);
        expect(contactLetterOffset(index, "Z")).toBeNull();
        expect(contactStickyAt(index, 0)).toMatchObject({ letter: "A", pushY: 0 });
        expect(contactStickyAt(index, 28 + 2 * 64 - 10)).toMatchObject({
            letter: "A",
            pushY: -18,
        });
    });

    it("builds a complete A to Z plus hash letter map", () => {
        const counts = letterCountMap([
            { letter: "A", count: 3, offset: 0 },
            { letter: "#", count: 1, offset: 3 },
        ]);
        expect(counts.get("A")).toBe(3);
        expect(counts.get("#")).toBe(1);
        expect(counts.get("B") ?? 0).toBe(0);
    });

    it("folds accents and keeps the server offsets even when hash is last", () => {
        const letters = [{ letter: "\u00C1", count: 3, offset: 0 }, { letter: "#", count: 1, offset: 3 }];
        expect(LETTER_INDEX_LETTERS.join("")).toBe("#ABCDEFGHIJKLMNOPQRSTUVWXYZ");
        const index = buildContactListIndex(letters);
        expect(contactLetterOffset(index, "A")).toBe(0);
        expect(letterCountMap(letters).get("A")).toBe(3);
        expect(contactItemOffsetAtY(index, contactLetterOffset(index, "#")!)).toBe(3);
    });

    it("keeps visible origins and masks personal labels", () => {
        const sources: ContactSource[] = [
            {
                integration_id: "int_shop",
                label: "Shop",
                kind: "whatsapp",
                personal: false,
                status: "active",
                connection_state: "connected",
            },
            {
                integration_id: "int_personal",
                label: "Work phone",
                kind: "whatsapp",
                personal: true,
                status: "active",
                connection_state: "connected",
            },
        ];
        expect(
            visibleOrigins(contact(1), { personalLabel: "My WhatsApp", sources }),
        ).toEqual([{ kind: "whatsapp", label: "Shop" }, { kind: "whatsapp", label: "Second" }]);
        expect(
            visibleOrigins(
                { origins: [{ integration_id: "int_personal", label: "Work", kind: "whatsapp" }] },
                { personalLabel: "My WhatsApp", sources },
            ),
        ).toEqual([{ kind: "whatsapp", label: "My WhatsApp" }]);
        expect(
            visibleOrigins(contact(1), {
                personalLabel: "My WhatsApp",
                selectedPersonal: true,
                sources,
            }),
        ).toEqual([{ kind: "whatsapp", label: "My WhatsApp" }]);
        expect(visibleOrigins(contact(1), { personalLabel: "My WhatsApp" })).toEqual([
            { kind: "whatsapp" }, { kind: "whatsapp" },
        ]);
        expect(visibleOrigins({ origins: [] }, { personalLabel: "My WhatsApp" })).toEqual([]);
    });

    it("keeps the list snapshot per organization", () => {
        resetContactsListSnapshots();
        expect(readContactsListSnapshot("org_1")).toBeNull();
        writeContactsListSnapshot("org_1", {
            integrationId: "int_shop",
            query: "ali",
            scrollY: 420,
        });
        expect(readContactsListSnapshot("org_1")).toEqual({
            integrationId: "int_shop",
            query: "ali",
            scrollY: 420,
        });
        const copy = readContactsListSnapshot("org_1");
        if (copy !== null) copy.scrollY = 0;
        expect(readContactsListSnapshot("org_1")?.scrollY).toBe(420);
        expect(readContactsListSnapshot("org_2")).toBeNull();
        writeContactsListSnapshot("", { integrationId: null, query: "", scrollY: 0 });
        expect(readContactsListSnapshot("")).toBeNull();
        resetContactsListSnapshots();
        expect(readContactsListSnapshot("org_1")).toBeNull();
    });
});
