import { describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import { AssistantMarkdown } from "./AssistantMarkdown";
import { AssistantMessage } from "./AssistantMessage";

function renderMarkdown(text: string) {
    return render(<AssistantMarkdown text={text} />);
}

describe("AssistantMarkdown", () => {
    it("renders paragraphs and preserves single line breaks", () => {
        const { container } = renderMarkdown("first line\nsecond line\n\nnew paragraph");
        const paragraphs = container.querySelectorAll("p");
        expect(paragraphs).toHaveLength(2);
        expect(paragraphs[0]?.querySelector("br")).not.toBeNull();
        expect(paragraphs[0]?.textContent).toContain("first line");
        expect(paragraphs[0]?.textContent).toContain("second line");
        expect(screen.getByText("new paragraph")).toBeInTheDocument();
    });

    it("renders compact headings for all four levels", () => {
        const { container } = renderMarkdown("# Top\n\n## Next\n\n### Third\n\n#### Fourth");
        expect(screen.getByRole("heading", { name: "Top" }).tagName).toBe("H4");
        expect(screen.getByRole("heading", { name: "Next" }).tagName).toBe("H5");
        expect(screen.getByRole("heading", { name: "Third" }).tagName).toBe("H6");
        expect(screen.getByRole("heading", { name: "Fourth" }).tagName).toBe("H6");
        expect(container.querySelectorAll("h1, h2, h3")).toHaveLength(0);
        expect(screen.getByRole("heading", { name: "Top" })).toHaveClass("poph-assistant__md-heading--1");
    });

    it("renders bold, italic, strikethrough and inline code", () => {
        renderMarkdown("a **bold** b *italic* c ~~gone~~ d `x + 1` e __strong__ f _soft_ g");
        expect(screen.getByText("bold").tagName).toBe("STRONG");
        expect(screen.getByText("strong").tagName).toBe("STRONG");
        expect(screen.getByText("italic").tagName).toBe("EM");
        expect(screen.getByText("soft").tagName).toBe("EM");
        expect(screen.getByText("gone").tagName).toBe("DEL");
        expect(screen.getByText("x + 1").tagName).toBe("CODE");
    });

    it("keeps underscores inside words as plain text", () => {
        const { container } = renderMarkdown("the file_name stays plain");
        expect(container.querySelector("em")).toBeNull();
        expect(screen.getByText(/file_name/)).toBeInTheDocument();
    });

    it("renders unordered, nested and ordered lists", () => {
        const { container } = renderMarkdown("- one\n- two\n  - nested\n\n1. first\n2. second");
        expect(screen.getByText("one")).toBeInTheDocument();
        expect(screen.getByText("two")).toBeInTheDocument();
        const nestedItem = screen.getByText("nested");
        expect(nestedItem.closest("ul")).not.toBeNull();
        expect(nestedItem.closest("li")?.parentElement?.tagName).toBe("UL");
        const lists = container.querySelectorAll("ul, ol");
        expect(lists.length).toBeGreaterThanOrEqual(3);
        expect(screen.getByText("first").closest("ol")).not.toBeNull();
        expect(screen.getByText("second").closest("ol")).not.toBeNull();
        expect(screen.getByText("two").closest("li")?.textContent).toContain("nested");
    });

    it("renders bullet lists with alternate markers", () => {
        renderMarkdown("* star item\n• round item");
        expect(screen.getByText("star item")).toBeInTheDocument();
        expect(screen.getByText("round item")).toBeInTheDocument();
    });

    it("renders fenced code blocks with a language", () => {
        const { container } = renderMarkdown("```ts\nconst x = 1;\nconst y = 2;\n```");
        const code = container.querySelector("pre code");
        expect(code?.textContent).toBe("const x = 1;\nconst y = 2;");
        expect(container.querySelector("pre")?.getAttribute("data-language")).toBe("ts");
    });

    it("renders blockquotes and horizontal rules", () => {
        const { container } = renderMarkdown("> quoted words\n> second line\n\nbefore\n\n---\n\nafter");
        const quote = container.querySelector("blockquote");
        expect(quote?.textContent).toContain("quoted words");
        expect(quote?.textContent).toContain("second line");
        expect(container.querySelector("hr")).not.toBeNull();
        expect(screen.getByText("before")).toBeInTheDocument();
        expect(screen.getByText("after")).toBeInTheDocument();
    });

    it("renders safe external links with opener protection", () => {
        renderMarkdown("See [the guide](https://example.com/guide) and [mail us](mailto:team@example.com).");
        const guide = screen.getByRole("link", { name: "the guide" });
        expect(guide).toHaveAttribute("href", "https://example.com/guide");
        expect(guide).toHaveAttribute("target", "_blank");
        expect(guide).toHaveAttribute("rel", "noopener noreferrer");
        const mail = screen.getByRole("link", { name: "mail us" });
        expect(mail).toHaveAttribute("href", "mailto:team@example.com");
    });

    it("renders markdown tables with alignment", () => {
        const { container } = renderMarkdown("| Name | Count |\n| --- | ---: |\n| apples | 3 |\n| pears | 5 |");
        expect(screen.getByRole("columnheader", { name: "Name" })).toBeInTheDocument();
        expect(screen.getByRole("cell", { name: "apples" })).toBeInTheDocument();
        expect(screen.getByRole("cell", { name: "3" })).toBeInTheDocument();
        expect(screen.getByRole("cell", { name: "pears" })).toBeInTheDocument();
        const headers = container.querySelectorAll("th");
        expect((headers[1] as HTMLElement).style.textAlign).toBe("right");
    });

    it("escapes raw HTML instead of creating elements", () => {
        const { container } = renderMarkdown('<script>alert("x")</script> and <img src=x onerror=alert(1)>');
        expect(container.querySelector("script")).toBeNull();
        expect(container.querySelector("img")).toBeNull();
        expect(container.textContent).toContain('<script>alert("x")</script>');
        expect(container.textContent).toContain("<img src=x onerror=alert(1)>");
    });

    it("neutralizes unsafe link schemes to plain text", () => {
        const { container } = renderMarkdown("[click](javascript:alert(1)) and [data](data:text/html,hi)");
        expect(container.querySelectorAll("a")).toHaveLength(0);
        expect(container.textContent).toContain("click");
        expect(container.textContent).toContain("data");
        expect(container.textContent).not.toContain("javascript:");
    });

    it("handles partial streaming tokens without dropping content", () => {
        expect(() => renderMarkdown("**bold start")).not.toThrow();
        expect(screen.getByText(/bold start/)).toBeInTheDocument();
        expect(() => renderMarkdown("*italic start")).not.toThrow();
        expect(screen.getByText(/italic start/)).toBeInTheDocument();
        expect(() => renderMarkdown("~~struck start")).not.toThrow();
        expect(screen.getByText(/struck start/)).toBeInTheDocument();
    });

    it("renders an unclosed fence as a code block during streaming", () => {
        const { container } = renderMarkdown("```\npartial code\nsecond line");
        expect(container.querySelector("pre code")?.textContent).toBe("partial code\nsecond line");
    });

    it("keeps an incomplete link as literal text during streaming", () => {
        const { container } = renderMarkdown("go [here](https://exa");
        expect(container.querySelector("a")).toBeNull();
        expect(container.textContent).toContain("[here](https://exa");
    });

    it("renders nothing for empty text", () => {
        const { container } = renderMarkdown("   ");
        expect(container.textContent).toBe("");
    });
});

describe("AssistantMessage markdown wiring", () => {
    it("renders assistant markdown and keeps user text plain", () => {
        const { container, rerender } = render(
            <AssistantMessage
                message={{ id: "m1", role: "assistant", text: "Answer **bold** here", createdAt: 1700000000000 }}
                activityOpen={false}
                onToggleActivity={() => undefined}
            />,
        );
        expect(container.querySelector(".poph-assistant__answer strong")?.textContent).toBe("bold");

        rerender(
            <AssistantMessage
                message={{ id: "m2", role: "user", text: "**not bold**\nsecond line", createdAt: 1700000000000 }}
                activityOpen={false}
                onToggleActivity={() => undefined}
            />,
        );
        expect(container.querySelector("strong")).toBeNull();
        expect(container.querySelector(".poph-assistant__bubble")?.textContent).toContain("**not bold**");
    });
});

