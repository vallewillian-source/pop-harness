import { prepareMessageSource } from "./shared";

describe("shared console module", () => {
    it("converts whatsapp emphasis to markdown", () => {
        expect(prepareMessageSource("a *b* c", "whatsapp")).toBe("a **b** c");
    });

    it("keeps markdown text unchanged in the markdown dialect", () => {
        expect(prepareMessageSource("plain text", "markdown")).toBe("plain text");
    });
});
