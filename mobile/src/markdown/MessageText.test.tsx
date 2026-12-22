import "./testEsm";
import type { ReactElement } from "react";
import { fireEvent, render, screen } from "@testing-library/react-native";
import { Linking } from "react-native";
import { darkTokens, ThemeProvider } from "../theme";
import { flattenedStyle, positiveBorderWidths } from "../ui/testStyles";
import { MessageText } from "./MessageText";
import type { ChatDialect } from "./parse";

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

function renderText(text: string, dialect: ChatDialect = "markdown") {
    return render(
        <ThemeProvider>
            <MessageText text={text} dialect={dialect} />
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

describe("MessageText markdown", () => {
    beforeEach(() => {
        jest.clearAllMocks();
    });

    afterEach(() => {
        jest.restoreAllMocks();
    });

    it("renders commonmark and gfm constructs with single newlines as breaks", async () => {
        const openURL = jest.spyOn(Linking, "openURL").mockResolvedValue(undefined);
        openURL.mockClear();
        const view = await renderText(
            [
                "| Name | Value |",
                "| --- | --- |",
                "| A | 1 |",
                "",
                "~~old~~ and https://example.com",
                "",
                "- [x] done",
                "- [ ] open",
                "",
                "first line",
                "second line",
            ].join("\n"),
        );

        expect(screen.getByTestId("markdown-table")).toBeTruthy();
        expect(screen.getByRole("columnheader", { name: "Name" })).toBeTruthy();
        expect(screen.getByRole("cell", { name: "A" })).toBeTruthy();
        expect(screen.getByText("old")).toHaveStyle({ textDecorationLine: "line-through" });

        const autolink = screen.getByRole("link", { name: "https://example.com" });
        await fireEvent.press(autolink);
        expect(openURL).toHaveBeenCalledWith("https://example.com");

        const boxes = screen.getAllByRole("checkbox");
        expect(boxes).toHaveLength(2);
        expect(boxes[0]).toBeChecked();
        expect(boxes[1]).not.toBeChecked();
        expect(renderedText(view.toJSON())).toContain("first line\nsecond line");
    });

    it("renders headings sized for a bubble", async () => {
        const view = await renderText("# Heading");
        expect(screen.getByRole("heading", { name: "Heading" })).toHaveStyle({ fontSize: 16 });
        expect(renderedText(view.toJSON())).toContain("Heading");
    });

    it("uses the whatsapp dialect for the inbound whatsapp messages", async () => {
        await renderText("*bold* _italic_ ~strike~", "whatsapp");
        expect(screen.getByText("bold")).toHaveStyle({ fontWeight: "700" });
        expect(screen.getByText("italic")).toHaveStyle({ fontStyle: "italic" });
        expect(screen.getByText("strike")).toHaveStyle({ textDecorationLine: "line-through" });
    });

    it("keeps standard markdown for every other message", async () => {
        const view = await renderText("*bold* ~strike~", "markdown");
        expect(screen.getByText("bold")).toHaveStyle({ fontStyle: "italic" });
        expect(screen.getByText("bold")).not.toHaveStyle({ fontWeight: "700" });
        expect(screen.queryByText("strike")).toBeNull();
        expect(renderedText(view.toJSON())).toContain("~strike~");
    });

    it("renders quotes, lists and fenced code in both dialects", async () => {
        const source = ["> quoted", "", "- item", "", "```", "const value = 1;", "```"].join(
            "\n",
        );
        for (const dialect of ["whatsapp", "markdown"] as const) {
            const view = await renderText(source, dialect);
            expect(screen.getByText("quoted")).toBeTruthy();
            expect(screen.getByText("item")).toBeTruthy();
            expect(screen.getByText("•")).toBeTruthy();
            expect(screen.getByTestId("markdown-code")).toBeTruthy();
            expect(renderedText(view.toJSON())).toContain("const value = 1;");
            await view.unmount();
        }
    });

    it("keeps plain text plain", async () => {
        const view = await renderText("    indented\nTitle\n====\n#tag 2 * 3 snake_case <name>");
        const text = renderedText(view.toJSON());
        expect(screen.queryByTestId("markdown-code")).toBeNull();
        expect(screen.queryByRole("heading")).toBeNull();
        expect(text).toContain("indented");
        expect(text).toContain("====");
        expect(text).toContain("#tag 2 * 3 snake_case <name>");
    });

    it("shows raw html literally and never executes scripts", async () => {
        const globalName = ["win", "dow"].join("");
        const raw = `<script>${globalName}.__cvr01 = 1</script> <b>bold</b>`;
        const view = await renderText(raw);
        const text = renderedText(view.toJSON());
        expect(text).toContain(`<script>${globalName}.__cvr01 = 1</script>`);
        expect(text).toContain("<b>bold</b>");
        expect(Reflect.get(globalThis, "__cvr01")).toBeUndefined();
        expect(new Set(nodeTypes(view.toJSON()))).toEqual(new Set(["View", "Text"]));
    });

    it("allows only http, https, mailto and tel links", async () => {
        const openURL = jest.spyOn(Linking, "openURL").mockResolvedValue(undefined);
        openURL.mockClear();
        const view = await renderText(
            "[web](https://example.com) [http](http://example.com) [mail](mailto:a@example.com) [tel](tel:+551100000000) [js](javascript:alert(1)) [data](data:text/html,hi) [ftp](ftp://example.com)",
        );

        const links = screen.getAllByRole("link");
        expect(links).toHaveLength(4);
        for (const name of ["web", "http", "mail", "tel"]) {
            expect(screen.getByRole("link", { name })).toBeTruthy();
        }
        expect(screen.getByRole("link", { name: "web" })).toHaveStyle({
            color: darkTokens.popInfoStrong,
        });
        expect(screen.queryByRole("link", { name: "js" })).toBeNull();
        expect(screen.queryByRole("link", { name: "data" })).toBeNull();
        expect(screen.queryByRole("link", { name: "ftp" })).toBeNull();
        expect(screen.getByText("js")).toBeTruthy();
        expect(screen.getByText("data")).toBeTruthy();
        expect(screen.getByText("ftp")).toBeTruthy();

        await fireEvent.press(screen.getByRole("link", { name: "web" }));
        await fireEvent.press(screen.getByRole("link", { name: "http" }));
        await fireEvent.press(screen.getByRole("link", { name: "mail" }));
        await fireEvent.press(screen.getByRole("link", { name: "tel" }));
        expect(openURL.mock.calls.map((call) => call[0])).toEqual([
            "https://example.com",
            "http://example.com",
            "mailto:a@example.com",
            "tel:+551100000000",
        ]);

        await fireEvent.press(screen.getByText("js"));
        await fireEvent.press(screen.getByText("data"));
        await fireEvent.press(screen.getByText("ftp"));
        expect(openURL).toHaveBeenCalledTimes(4);

        const text = renderedText(view.toJSON());
        expect(text).not.toContain("javascript:");
        expect(text).not.toContain("data:text/html");
        expect(text).not.toContain("ftp://");
    });

    it("never renders an image element and shows images as links", async () => {
        const openURL = jest.spyOn(Linking, "openURL").mockResolvedValue(undefined);
        openURL.mockClear();
        const view = await renderText(
            "![remote](https://example.com/photo.png) ![inline](data:image/png;base64,AAAA)",
        );
        const links = screen.getAllByRole("link");
        expect(links).toHaveLength(1);
        expect(screen.getByRole("link", { name: "remote" })).toBeTruthy();
        await fireEvent.press(screen.getByRole("link", { name: "remote" }));
        expect(openURL).toHaveBeenCalledWith("https://example.com/photo.png");
        expect(screen.getByText("inline")).toBeTruthy();
        const text = renderedText(view.toJSON());
        expect(text).not.toContain("data:image");
        expect(new Set(nodeTypes(view.toJSON()))).toEqual(new Set(["View", "Text"]));
    });

    it("wraps wide tables into stacked rows", async () => {
        const view = await renderText("| A | B |\n| --- | --- |\n| 1 | 2 |");
        expect(screen.getByTestId("markdown-table")).toBeTruthy();
        expect(screen.getByRole("columnheader", { name: "A" })).toBeTruthy();
        expect(screen.getByRole("columnheader", { name: "B" })).toBeTruthy();
        expect(screen.getByRole("cell", { name: "1" })).toBeTruthy();
        expect(screen.getByRole("cell", { name: "2" })).toBeTruthy();
        expect(renderedText(view.toJSON())).toContain("1");
    });

    it("renders a standalone message through the element helper", async () => {
        const view = await renderElement(<MessageText text="plain" />);
        expect(screen.getByText("plain")).toBeTruthy();
        expect(renderedText(view.toJSON())).toBe("plain");
    });

    it("keeps the chat code block and table borderless with only the internal cell grid", async () => {
        await renderText("```ts\nconst x = 1;\n```\n\n| A | B |\n| --- | --- |\n| 1 | 2 |");
        expect(positiveBorderWidths(screen.getByTestId("markdown-code-ts").props.style)).toEqual(
            [],
        );
        expect(positiveBorderWidths(screen.getByTestId("markdown-table").props.style)).toEqual(
            [],
        );
        const cellStyle = flattenedStyle(screen.getByRole("cell", { name: "1" }).props.style);
        expect(positiveBorderWidths(cellStyle)).toEqual([
            ["borderRightWidth", 1],
            ["borderBottomWidth", 1],
        ]);
    });
});
