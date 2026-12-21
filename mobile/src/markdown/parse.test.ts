import "./testEsm";
import type { Root } from "mdast";
import { parseBotMarkdown, parseChatMarkdown } from "./parse";

type InspectNode = {
    type?: string;
    value?: string;
    url?: string;
    children?: InspectNode[];
};

function collect(node: unknown, type: string, found: InspectNode[] = []): InspectNode[] {
    if (typeof node !== "object" || node === null) return found;
    const candidate = node as InspectNode;
    if (candidate.type === type) found.push(candidate);
    for (const child of candidate.children ?? []) collect(child, type, found);
    return found;
}

function textOf(node: unknown): string {
    if (typeof node !== "object" || node === null) return "";
    const candidate = node as InspectNode;
    if (typeof candidate.value === "string") return candidate.value;
    return (candidate.children ?? []).map(textOf).join("");
}

function rootOf(root: Root): InspectNode {
    return root as unknown as InspectNode;
}

describe("parseChatMarkdown", () => {
    it("uses the whatsapp dialect for inbound whatsapp messages", () => {
        const root = rootOf(parseChatMarkdown("*bold* _italic_ ~strike~", "whatsapp"));
        expect(textOf(collect(root, "strong")[0])).toBe("bold");
        expect(textOf(collect(root, "emphasis")[0])).toBe("italic");
        expect(textOf(collect(root, "delete")[0])).toBe("strike");
    });

    it("keeps standard markdown for every other message", () => {
        const root = rootOf(parseChatMarkdown("*bold* ~strike~", "markdown"));
        expect(textOf(collect(root, "emphasis")[0])).toBe("bold");
        expect(collect(root, "strong")).toHaveLength(0);
        expect(collect(root, "delete")).toHaveLength(0);
        expect(textOf(root)).toContain("~strike~");
    });

    it("parses gfm tables, task lists and autolinks", () => {
        const root = rootOf(
            parseChatMarkdown(
                [
                    "| Name | Value |",
                    "| --- | --- |",
                    "| A | 1 |",
                    "",
                    "https://example.com",
                    "",
                    "- [x] done",
                    "- [ ] open",
                ].join("\n"),
            ),
        );
        expect(collect(root, "table")).toHaveLength(1);
        expect(collect(root, "link")[0]?.url).toBe("https://example.com");
        const items = collect(root, "listItem");
        expect(items).toHaveLength(2);
        expect(items[0]?.children?.[0]?.type).toBe("paragraph");
        expect(textOf(root)).toContain("done");
        expect(textOf(root)).toContain("open");
    });

    it("parses quotes, lists and fenced code in both dialects", () => {
        const source = ["> quoted", "", "- item", "", "```", "const value = 1;", "```"].join("\n");
        for (const dialect of ["whatsapp", "markdown"] as const) {
            const root = rootOf(parseChatMarkdown(source, dialect));
            expect(textOf(collect(root, "blockquote")[0])).toContain("quoted");
            expect(collect(root, "list")[0]?.children).toHaveLength(1);
            expect(textOf(collect(root, "listItem")[0])).toBe("item");
            expect(collect(root, "code")[0]?.value).toBe("const value = 1;");
        }
    });

    it("does not alter code spans or fenced blocks", () => {
        const source = "`~code~` and _real_\n\n```\n~block~\n```\n";
        const root = rootOf(parseChatMarkdown(source, "whatsapp"));
        expect(collect(root, "inlineCode")[0]?.value).toBe("~code~");
        expect(collect(root, "code")[0]?.value).toBe("~block~");
        expect(textOf(collect(root, "emphasis")[0])).toBe("real");
    });

    it("keeps raw html literal and never turns it into html nodes", () => {
        const globalName = ["win", "dow"].join("");
        const raw = `<script>${globalName}.__cvr01 = 1</script> <b>bold</b>`;
        const root = rootOf(parseChatMarkdown(raw));
        expect(collect(root, "html")).toHaveLength(0);
        expect(textOf(root)).toContain(`<script>${globalName}.__cvr01 = 1</script>`);
        expect(textOf(root)).toContain("<b>bold</b>");
    });

    it("parses unsafe link schemes as link nodes with their raw url", () => {
        const root = rootOf(
            parseChatMarkdown(
                "[web](https://example.com) [js](javascript:alert\\(1\\)) [data](data:text/html,hi)",
            ),
        );
        const urls = collect(root, "link").map((node) => node.url);
        expect(urls).toContain("https://example.com");
        expect(urls.some((url) => url?.startsWith("javascript:"))).toBe(true);
        expect(urls.some((url) => url?.startsWith("data:"))).toBe(true);
    });
});

describe("parseBotMarkdown", () => {
    it("parses bold, italic, strikethrough and inline code", () => {
        const root = rootOf(
            parseBotMarkdown("a **bold** b *italic* c ~~gone~~ d `x + 1` e __strong__ f _soft_ g"),
        );
        expect(textOf(collect(root, "strong")[0])).toBe("bold");
        expect(textOf(collect(root, "strong")[1])).toBe("strong");
        expect(textOf(collect(root, "emphasis")[0])).toBe("italic");
        expect(textOf(collect(root, "emphasis")[1])).toBe("soft");
        expect(textOf(collect(root, "delete")[0])).toBe("gone");
        expect(collect(root, "inlineCode")[0]?.value).toBe("x + 1");
    });

    it("keeps underscores inside words plain", () => {
        const root = rootOf(parseBotMarkdown("the file_name stays plain"));
        expect(collect(root, "emphasis")).toHaveLength(0);
        expect(textOf(root)).toBe("the file_name stays plain");
    });

    it("keeps single tildes literal", () => {
        const root = rootOf(parseBotMarkdown("~strike~ and ~~gone~~"));
        expect(collect(root, "delete")).toHaveLength(1);
        expect(textOf(root)).toContain("~strike~");
    });

    it("parses nested and ordered lists", () => {
        const root = rootOf(parseBotMarkdown("- one\n- two\n  - nested\n\n1. first\n2. second"));
        expect(collect(root, "list")).toHaveLength(3);
        expect(textOf(root)).toContain("one");
        expect(textOf(root)).toContain("nested");
        expect(textOf(root)).toContain("first");
        expect(textOf(root)).toContain("second");
    });

    it("normalizes round bullet markers outside fenced code", () => {
        const root = rootOf(parseBotMarkdown("* star item\n• round item\n\n```\n• code\n```"));
        const items = collect(root, "listItem");
        expect(items).toHaveLength(2);
        expect(textOf(collect(root, "list")[0])).toContain("star item");
        expect(textOf(collect(root, "list")[1])).toContain("round item");
        expect(collect(root, "code")[0]?.value).toBe("• code");
    });

    it("parses headings, tables, blockquotes and rules", () => {
        const root = rootOf(
            parseBotMarkdown(
                [
                    "# Top",
                    "",
                    "## Next",
                    "",
                    "> quoted",
                    "",
                    "| Name | Count |",
                    "| --- | ---: |",
                    "| apples | 3 |",
                    "",
                    "---",
                ].join("\n"),
            ),
        );
        expect(collect(root, "heading")).toHaveLength(2);
        expect(collect(root, "blockquote")).toHaveLength(1);
        expect(collect(root, "table")).toHaveLength(1);
        expect(collect(root, "thematicBreak")).toHaveLength(1);
    });

    it("keeps an unclosed fence as code content", () => {
        const root = rootOf(parseBotMarkdown("```\npartial code\nsecond line"));
        expect(collect(root, "code")[0]?.value).toBe("partial code\nsecond line");
    });

    it("keeps an incomplete link visible and autolinks the trailing url", () => {
        const root = rootOf(parseBotMarkdown("go [here](https://exa"));
        expect(collect(root, "link")[0]?.url).toBe("https://exa");
        expect(textOf(root)).toContain("[here](https://exa");
    });
});
