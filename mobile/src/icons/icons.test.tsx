import { render } from "@testing-library/react-native";
import {
    ALL_ICONS,
    GLYPHS,
    GLYPH_STROKE_WIDTH,
    GLYPH_VIEWBOX,
    IconAddressBook,
    IconEmoji,
    IconSearch,
} from "./icons";

describe("icons", () => {
    it("uses the 24 grid with stroke 1.8", () => {
        expect(GLYPH_VIEWBOX).toBe("0 0 24 24");
        expect(GLYPH_STROKE_WIDTH).toBe(1.8);
    });

    it("exposes the full SofaUI glyph set", () => {
        expect(Object.keys(ALL_ICONS)).toHaveLength(63);
    });

    it("exposes the address book glyph in the shared stroke style", async () => {
        expect(ALL_ICONS.IconAddressBook).toBe(IconAddressBook);
        expect(GLYPHS.IconAddressBook.length).toBeGreaterThan(0);
        const { toJSON } = await render(<IconAddressBook size={20} color="#f5a623" />);
        const tree = JSON.stringify(toJSON());
        expect(tree).toContain("M9 3v18");
        expect(GLYPH_STROKE_WIDTH).toBe(1.8);
    });

    it("exposes the emoji glyph in the shared stroke style", async () => {
        expect(ALL_ICONS.IconEmoji).toBe(IconEmoji);
        expect(GLYPHS.IconEmoji.length).toBeGreaterThan(0);
        const { toJSON } = await render(<IconEmoji size={20} color="#f5a623" />);
        const tree = JSON.stringify(toJSON());
        expect(tree).toContain("M8.5 14s1.3 2 3.5 2 3.5-2 3.5-2");
        expect(GLYPH_STROKE_WIDTH).toBe(1.8);
    });

    it("renders a glyph with size and color", async () => {
        const { toJSON } = await render(<IconSearch size={20} color="#f5a623" />);
        const tree = JSON.stringify(toJSON());
        expect(tree).toContain("16.5 16.5 4 4");
    });
});
