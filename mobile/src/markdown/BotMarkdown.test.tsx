import "./testEsm";
import type { ReactElement } from "react";
import { fireEvent, render, screen } from "@testing-library/react-native";
import { Linking } from "react-native";
import { darkTokens, fontFamilies, ThemeProvider } from "../theme";
import { flattenedStyle, positiveBorderWidths } from "../ui/testStyles";
import { BotMarkdown } from "./BotMarkdown";

jest.mock("@expo-google-fonts/ibm-plex-sans", () => ({
    IBMPlexSans_400Regular: 1,
    IBMPlexSans_600SemiBold: 2,
    IBMPlexSans_700Bold: 3,
    useFonts: () => [true, null],
}));

jest.mock("@expo-google-fonts/ibm-plex-mono", () => ({
    IBMPlexMono_400Regular: 4,
    useFonts: () => [true, null],
}));

jest.mock("@react-native-async-storage/async-storage", () => ({
    getItem: jest.fn(async () => null),
    setItem: jest.fn(async () => undefined),
    removeItem: jest.fn(async () => undefined),
}));

function renderMarkdown(text: string) {
    return render(
        <ThemeProvider>
            <BotMarkdown text={text} />
        </ThemeProvider>,
    );
}

function renderElement(element: ReactElement) {
    return render(<ThemeProvider>{element}</ThemeProvider>);
}

function renderedText(node: unknown): string {
    if (typeof node === "string") return node;
    if (Array.isArray(node)) return node.map(renderedText).join("");
    if (node !== null && typeof node === "object" && "children" in node) {
        return renderedText((node as { children?: unknown }).children);
    }
    return "";
}

function nodeTypes(node: unknown, found: string[] = []): string[] {
    if (Array.isArray(node)) {
        for (const item of node) nodeTypes(item, found);
        return found;
    }
    if (node !== null && typeof node === "object") {
        const candidate = node as { type?: string; children?: unknown };
        if (typeof candidate.type === "string") found.push(candidate.type);
        nodeTypes(candidate.children, found);
    }
    return found;
}

describe("BotMarkdown", () => {
    beforeEach(() => {
        jest.clearAllMocks();
    });

    afterEach(() => {
        jest.restoreAllMocks();
    });

    it("renders paragraphs and preserves single line breaks", async () => {
        const view = await renderMarkdown("first line\nsecond line\n\nnew paragraph");
        const text = renderedText(view.toJSON());
        expect(text).toContain("first line\nsecond line");
        expect(text).toContain("new paragraph");
        expect(screen.getByText("new paragraph")).toBeTruthy();
    });

    it("renders compact headings for all four levels", async () => {
        await renderMarkdown("# Top\n\n## Next\n\n### Third\n\n#### Fourth");
        expect(screen.getByRole("heading", { name: "Top" })).toHaveStyle({ fontSize: 15 });
        expect(screen.getByRole("heading", { name: "Next" })).toHaveStyle({ fontSize: 14 });
        expect(screen.getByRole("heading", { name: "Third" })).toHaveStyle({ fontSize: 13 });
        expect(screen.getByRole("heading", { name: "Fourth" })).toHaveStyle({ fontSize: 13 });
        expect(screen.getAllByRole("heading")).toHaveLength(4);
    });

    it("renders bold, italic, strikethrough and inline code", async () => {
        await renderMarkdown(
            "a **bold** b *italic* c ~~gone~~ d `x + 1` e __strong__ f _soft_ g",
        );
        expect(screen.getByText("bold")).toHaveStyle({ fontWeight: "700" });
        expect(screen.getByText("strong")).toHaveStyle({ fontWeight: "700" });
        expect(screen.getByText("italic")).toHaveStyle({ fontStyle: "italic" });
        expect(screen.getByText("soft")).toHaveStyle({ fontStyle: "italic" });
        expect(screen.getByText("gone")).toHaveStyle({ textDecorationLine: "line-through" });
        expect(screen.getByText("x + 1")).toHaveStyle({ fontFamily: fontFamilies.monoRegular });
    });

    it("keeps underscores inside words as plain text", async () => {
        const view = await renderMarkdown("the file_name stays plain");
        expect(renderedText(view.toJSON())).toContain("file_name");
        expect(JSON.stringify(view.toJSON())).not.toContain("italic");
    });

    it("keeps single tildes literal", async () => {
        const view = await renderMarkdown("~strike~ and ~~gone~~");
        expect(renderedText(view.toJSON())).toContain("~strike~");
        expect(screen.getByText("gone")).toHaveStyle({ textDecorationLine: "line-through" });
    });

    it("renders unordered, nested and ordered lists", async () => {
        const view = await renderMarkdown("- one\n- two\n  - nested\n\n1. first\n2. second");
        const text = renderedText(view.toJSON());
        expect(text).toContain("one");
        expect(text).toContain("two");
        expect(text).toContain("nested");
        expect(text).toContain("first");
        expect(text).toContain("second");
        expect(screen.getAllByText("•")).toHaveLength(3);
        expect(screen.getByText("1.")).toBeTruthy();
        expect(screen.getByText("2.")).toBeTruthy();
    });

    it("renders bullet lists with alternate markers", async () => {
        const view = await renderMarkdown("* star item\n• round item");
        const text = renderedText(view.toJSON());
        expect(text).toContain("star item");
        expect(text).toContain("round item");
        expect(screen.getAllByText("•")).toHaveLength(2);
    });

    it("renders fenced code blocks with a language", async () => {
        const view = await renderMarkdown("```ts\nconst x = 1;\nconst y = 2;\n```");
        expect(screen.getByTestId("markdown-code-ts")).toBeTruthy();
        expect(renderedText(view.toJSON())).toContain("const x = 1;\nconst y = 2;");
        expect(screen.getByText("const x = 1;\nconst y = 2;")).toHaveStyle({
            fontFamily: fontFamilies.monoRegular,
        });
    });

    it("renders blockquotes and horizontal rules", async () => {
        const view = await renderMarkdown("> quoted words\n> second line\n\nbefore\n\n---\n\nafter");
        const text = renderedText(view.toJSON());
        expect(text).toContain("quoted words");
        expect(text).toContain("second line");
        expect(screen.getByTestId("markdown-hr")).toBeTruthy();
        expect(screen.getByText("before")).toBeTruthy();
        expect(screen.getByText("after")).toBeTruthy();
    });

    it("renders safe external links with opener protection", async () => {
        const openURL = jest.spyOn(Linking, "openURL").mockResolvedValue(undefined);
        openURL.mockClear();
        await renderMarkdown(
            "See [the guide](https://example.com/guide) and [mail us](mailto:team@example.com) and [call](tel:+551100000000).",
        );
        const guide = screen.getByRole("link", { name: "the guide" });
        expect(guide).toHaveStyle({ color: darkTokens.popInfoStrong });
        const mail = screen.getByRole("link", { name: "mail us" });
        const call = screen.getByRole("link", { name: "call" });
        await fireEvent.press(guide);
        await fireEvent.press(mail);
        await fireEvent.press(call);
        expect(openURL.mock.calls.map((item) => item[0])).toEqual([
            "https://example.com/guide",
            "mailto:team@example.com",
            "tel:+551100000000",
        ]);
    });

    it("renders markdown tables with alignment", async () => {
        await renderMarkdown("| Name | Count |\n| --- | ---: |\n| apples | 3 |\n| pears | 5 |");
        expect(screen.getByTestId("markdown-table")).toBeTruthy();
        expect(screen.getByRole("columnheader", { name: "Name" })).toBeTruthy();
        expect(screen.getByRole("columnheader", { name: "Count" })).toHaveStyle({
            textAlign: "right",
        });
        expect(screen.getByRole("cell", { name: "apples" })).toBeTruthy();
        expect(screen.getByRole("cell", { name: "3" })).toBeTruthy();
        expect(screen.getByRole("cell", { name: "pears" })).toBeTruthy();
        expect(screen.getByRole("cell", { name: "5" })).toBeTruthy();
    });

    it("escapes raw HTML instead of creating elements", async () => {
        const view = await renderMarkdown(
            '<script>alert("x")</script> and <img src=x onerror=alert(1)>',
        );
        const text = renderedText(view.toJSON());
        expect(text).toContain('<script>alert("x")</script>');
        expect(text).toContain("<img src=x onerror=alert(1)>");
        expect(new Set(nodeTypes(view.toJSON()))).toEqual(new Set(["View", "Text"]));
    });

    it("neutralizes unsafe link schemes to plain text", async () => {
        const openURL = jest.spyOn(Linking, "openURL").mockResolvedValue(undefined);
        openURL.mockClear();
        const view = await renderMarkdown(
            "[click](javascript:alert(1)) and [data](data:text/html,hi)",
        );
        expect(screen.queryAllByRole("link")).toHaveLength(0);
        const text = renderedText(view.toJSON());
        expect(text).toContain("click");
        expect(text).toContain("data");
        expect(text).not.toContain("javascript:");
        expect(text).not.toContain("data:text/html");
        await fireEvent.press(screen.getByText("click"));
        expect(openURL).not.toHaveBeenCalled();
    });

    it("handles partial streaming tokens without dropping content", async () => {
        for (const source of ["**bold start", "*italic start", "~~struck start"]) {
            const view = await renderMarkdown(source);
            const text = renderedText(view.toJSON());
            expect(text).toContain(source.slice(2));
            await view.unmount();
        }
    });

    it("renders an unclosed fence as a code block during streaming", async () => {
        const view = await renderMarkdown("```\npartial code\nsecond line");
        expect(screen.getByTestId("markdown-code")).toBeTruthy();
        expect(renderedText(view.toJSON())).toContain("partial code\nsecond line");
    });

    it("keeps an incomplete link visible during streaming", async () => {
        const view = await renderMarkdown("go [here](https://exa");
        expect(renderedText(view.toJSON())).toContain("[here](https://exa");
    });

    it("renders nothing for empty text", async () => {
        const view = await renderMarkdown("   ");
        expect(view.toJSON()).toBeNull();
    });

    it("renders a standalone message through the element helper", async () => {
        const view = await renderElement(<BotMarkdown text="plain **bold**" />);
        expect(renderedText(view.toJSON())).toBe("plain bold");
    });

    it("removes code and table outlines while keeping the table grid and blockquote line", async () => {
        await renderMarkdown(
            "`inline`\n\n```ts\nconst x = 1;\n```\n\n> quoted\n\n| A | B |\n| --- | --- |\n| 1 | 2 |",
        );
        expect(positiveBorderWidths(screen.getByText("inline").props.style)).toEqual([]);
        expect(positiveBorderWidths(screen.getByTestId("markdown-code-ts").props.style)).toEqual(
            [],
        );
        expect(positiveBorderWidths(screen.getByTestId("markdown-table").props.style)).toEqual(
            [],
        );
        const cellStyle = flattenedStyle(screen.getByRole("cell", { name: "1" }).props.style);
        expect(cellStyle.borderRightWidth).toBe(1);
        expect(cellStyle.borderBottomWidth).toBe(1);
        expect(positiveBorderWidths(cellStyle)).toEqual([
            ["borderRightWidth", 1],
            ["borderBottomWidth", 1],
        ]);
    });
});
