import { describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ConversationMessage as Message } from "../../../api/conversation";
import { ConversationMessage } from "../ConversationMessage";
import { MessageText } from "./MessageText";
import { prepareMessageSource, type ChatDialect } from "./remarkChatDialect";

function renderText(text: string, dialect: ChatDialect = "markdown") {
    return render(<MessageText text={text} dialect={dialect} />);
}

function message(overrides: Partial<Message> = {}): Message {
    return {
        id: "msg_1",
        org_id: "org_1",
        conversation_id: "conv_1",
        direction: "in",
        role: "user",
        origin: "human",
        author_id: null,
        author_name: null,
        text: "hello",
        attachments: null,
        turn_id: null,
        created_at: 1_700_000_000_000,
        ...overrides,
    };
}

describe("MessageText markdown", () => {
    it("renders commonmark and gfm constructs with single newlines as breaks", () => {
        const { container } = renderText(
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

        expect(screen.getByRole("table")).toBeInTheDocument();
        expect(screen.getByText("old").tagName).toBe("DEL");
        const autolink = screen.getByRole("link", { name: "https://example.com" });
        expect(autolink).toHaveAttribute("href", "https://example.com");
        const boxes = container.querySelectorAll('input[type="checkbox"]');
        expect(boxes).toHaveLength(2);
        expect((boxes[0] as HTMLInputElement).checked).toBe(true);
        expect(container.querySelector("br")).not.toBeNull();
    });

    it("renders headings sized for a bubble", () => {
        renderText("# Heading");
        expect(screen.getByRole("heading", { level: 1, name: "Heading" })).toBeInTheDocument();
    });

    it("uses the whatsapp dialect for the inbound whatsapp messages", () => {
        const source = "*bold* _italic_ ~strike~";
        const { container } = renderText(source, "whatsapp");
        expect(container.querySelector("strong")?.textContent).toBe("bold");
        expect(container.querySelector("em")?.textContent).toBe("italic");
        expect(container.querySelector("del")?.textContent).toBe("strike");
    });

    it("keeps standard markdown for every other message", () => {
        const { container } = renderText("*bold* ~strike~", "markdown");
        expect(container.querySelector("em")?.textContent).toBe("bold");
        expect(container.querySelector("strong")).toBeNull();
        expect(container.querySelector("del")).toBeNull();
        expect(container.textContent).toContain("~strike~");
    });

    it("renders quotes, lists and fenced code in both dialects", () => {
        const source = ["> quoted", "", "- item", "", "```", "const value = 1;", "```"].join(
            "\n",
        );
        for (const dialect of ["whatsapp", "markdown"] as const) {
            const { container, unmount } = renderText(source, dialect);
            expect(container.querySelector("blockquote")?.textContent).toContain("quoted");
            expect(container.querySelector("ul li")?.textContent).toBe("item");
            expect(container.querySelector("pre code")?.textContent).toContain("const value = 1;");
            unmount();
        }
    });

    it("keeps plain text plain", () => {
        const { container } = renderText(
            "    indented\nTitle\n====\n#tag 2 * 3 snake_case <name>",
        );
        expect(container.querySelector("pre")).toBeNull();
        expect(container.querySelector("code")).toBeNull();
        expect(container.querySelector("h1")).toBeNull();
        expect(container.textContent).toContain("indented");
        expect(container.textContent).toContain("====");
        expect(container.textContent).toContain("#tag 2 * 3 snake_case <name>");
    });

    it("shows raw html literally and never executes scripts", () => {
        const { container } = renderText(
            '<script>window.__cvr01 = 1</script> <b>bold</b>',
        );
        expect(container.querySelector("script")).toBeNull();
        expect(container.querySelector("b")).toBeNull();
        expect(container.textContent).toContain("<script>window.__cvr01 = 1</script>");
        expect(container.textContent).toContain("<b>bold</b>");
        expect((window as unknown as { __cvr01?: number }).__cvr01).toBeUndefined();
    });

    it("allows only http, https, mailto and tel links with safe rel", () => {
        renderText(
            "[web](https://example.com) [http](http://example.com) [mail](mailto:a@example.com) [tel](tel:+551100000000) [js](javascript:alert(1)) [data](data:text/html,hi) [ftp](ftp://example.com)",
        );
        const links = screen.getAllByRole("link");
        expect(links.map((link) => link.getAttribute("href"))).toEqual([
            "https://example.com",
            "http://example.com",
            "mailto:a@example.com",
            "tel:+551100000000",
        ]);
        for (const link of links) {
            expect(link).toHaveAttribute("target", "_blank");
            expect(link.getAttribute("rel")).toContain("noopener");
            expect(link.getAttribute("rel")).toContain("noreferrer");
            expect(link.getAttribute("rel")).toContain("nofollow");
        }
        expect(screen.getByText("js")).toBeInTheDocument();
        expect(screen.getByText("data")).toBeInTheDocument();
    });

    it("never renders an image element and shows images as links", () => {
        const { container } = renderText(
            "![remote](https://example.com/photo.png) ![inline](data:image/png;base64,AAAA)",
        );
        expect(container.querySelector("img")).toBeNull();
        const links = screen.getAllByRole("link");
        expect(links).toHaveLength(1);
        expect(links[0]).toHaveAttribute("href", "https://example.com/photo.png");
        expect(links[0]).toHaveAttribute("rel", "noopener noreferrer nofollow");
        expect(container.textContent).toContain("inline");
    });

    it("copies a fenced code block from a keyboard reachable button", async () => {
        const user = userEvent.setup();
        const writeText = vi.fn(async () => undefined);
        Object.defineProperty(navigator, "clipboard", {
            configurable: true,
            value: { writeText },
        });
        renderText("```\nconst value = 1;\n```");
        const button = screen.getByRole("button", { name: "Copy code" });
        await user.click(button);
        expect(writeText).toHaveBeenCalledWith("const value = 1;\n");
        expect(screen.getByRole("button", { name: "Copied" })).toBeInTheDocument();
    });

    it("wraps wide tables inside a scroll container", () => {
        const { container } = renderText("| A | B |\n| --- | --- |\n| 1 | 2 |");
        expect(container.querySelector(".poph-msg-md__table table")).not.toBeNull();
    });
});

describe("conversation message dialect by channel and direction", () => {
    function build(overrides: Partial<Message>, channel: string | null) {
        return render(
            <ul>
                <ConversationMessage
                    message={message(overrides)}
                    orgId="org_1"
                    conversationId="conv_1"
                    clientName="Ana"
                    agentName="Bia"
                    actorName="Marina"
                    channel={channel}
                />
            </ul>,
        );
    }

    it("uses the whatsapp dialect only for inbound whatsapp messages", () => {
        const inbound = build({ text: "~strike~" }, "whatsapp");
        expect(inbound.container.querySelector("del")?.textContent).toBe("strike");
        inbound.unmount();

        const outbound = build(
            { text: "~strike~", direction: "out", origin: "human" },
            "whatsapp",
        );
        expect(outbound.container.querySelector("del")).toBeNull();
        expect(outbound.container.textContent).toContain("~strike~");
        outbound.unmount();

        const site = build({ text: "~strike~" }, "site");
        expect(site.container.querySelector("del")).toBeNull();
        expect(site.container.textContent).toContain("~strike~");
    });
});

describe("message source preparation", () => {
    it("does not alter code spans or fenced blocks", () => {
        const source = "`~code~` and _real_\n\n```\n~block~\n```\n";
        expect(prepareMessageSource(source, "whatsapp")).toContain("`~code~`");
        expect(prepareMessageSource(source, "whatsapp")).toContain("~block~");
        expect(prepareMessageSource(source, "whatsapp")).toContain("*real*");
    });
});
