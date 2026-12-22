import { fontFamilies, typography } from "./typography";

describe("typography", () => {
    it("defines titleSm as 15/20 semibold", () => {
        expect(typography.titleSm).toEqual({
            fontFamily: fontFamilies.sansSemibold,
            fontSize: 15,
            lineHeight: 20,
            letterSpacing: -0.3,
            fontWeight: "600",
        });
    });
});
