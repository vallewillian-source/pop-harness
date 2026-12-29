import { render } from "@testing-library/react-native";
import { AMBER_TOP, INK, REST_BODY } from "@console/mascot/geometry";
import { MascotIcon } from "./MascotIcon";

const draw = async (node: React.ReactElement) => JSON.stringify((await render(node)).toJSON());

describe("MascotIcon", () => {
    it("draws the shared Console silhouette in amber", async () => {
        const tree = await draw(<MascotIcon size={28} />);
        expect(tree).toContain(REST_BODY.slice(0, 40));
        expect(tree).toContain('"brushRef":"mascot');
        expect(AMBER_TOP).toBe("#f9b434");
        expect(INK).toBe("#16120a");
    });

    it("follows one color when a bar asks for it", async () => {
        const tree = await draw(<MascotIcon size={22} color="#808890" faceColor="#101214" />);
        expect(tree).not.toContain("brushRef");
    });

    it("never repeats a paint id between two icons", async () => {
        const tree = await draw(
            <>
                <MascotIcon size={28} />
                <MascotIcon size={28} />
            </>,
        );
        const ids = [...tree.matchAll(/"brushRef":"(mascot[^"]*)"/g)].map((match) => match[1]);
        expect(new Set(ids).size).toBe(2);
    });
});
