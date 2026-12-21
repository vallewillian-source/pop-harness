import { render } from "@testing-library/react-native";
import { ALL_ICONS, GLYPH_STROKE_WIDTH, GLYPH_VIEWBOX, IconSearch } from "./icons";

describe("icons", () => {
    it("uses the 24 grid with stroke 1.8", () => {
        expect(GLYPH_VIEWBOX).toBe("0 0 24 24");
        expect(GLYPH_STROKE_WIDTH).toBe(1.8);
    });

    it("exposes the full SofaUI glyph set", () => {
        expect(Object.keys(ALL_ICONS)).toHaveLength(59);
    });

    it("renders a glyph with size and color", async () => {
        const { toJSON } = await render(<IconSearch size={20} color="#f5a623" />);
        const tree = JSON.stringify(toJSON());
        expect(tree).toContain("16.5 16.5 4 4");
    });
});
