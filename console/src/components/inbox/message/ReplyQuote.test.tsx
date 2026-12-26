import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { forceLocale } from "../../../i18n";
import { catalogText } from "../../../media/mediaText";
import {
    replyFixturesC,
    replyFixturesL,
    type ReplyCFixture,
} from "../../../replies/fixtures";
import { replySummary } from "../../../replies/replySummary";
import { ReplyQuote } from "./ReplyQuote";

beforeEach(() => {
    forceLocale("pt-BR");
});

function summaryTextOfFixture(fixture: ReplyCFixture): string {
    const expected = fixture.expect;
    if (expected.isUnavailable === true) return expected.text;
    const distinctLabel = expected.label !== "" && expected.label !== expected.text;
    const body = distinctLabel ? `${expected.label}: ${expected.text}` : expected.text;
    if (expected.duration === "") return body;
    return `${body}${expected.text !== expected.label ? " · " : " "}${expected.duration}`;
}

describe("reply quote block C rules", () => {
    it.each(replyFixturesC)("$rule $title", (fixture) => {
        const onJump = vi.fn();
        const { container } = render(
            <ReplyQuote reply={fixture.reply} context={fixture.context} onJump={onJump} />,
        );
        const quote = container.querySelector(".poph-reply-quote") as HTMLElement;
        expect(quote).not.toBeNull();
        expect(quote.dataset.authorToken).toBe(fixture.expect.colorToken);
        expect(quote.dataset.kind).toBe(fixture.reply.kind);

        const name = quote.querySelector(".poph-reply-quote__name");
        if (fixture.expect.name === null) {
            expect(name).toBeNull();
        } else {
            expect(name).toHaveTextContent(fixture.expect.name);
        }

        const line = quote.querySelector(".poph-reply-quote__line") as HTMLElement;
        expect(line.textContent).toContain(fixture.expect.text);
        if (fixture.expect.duration !== "") {
            expect(line.textContent).toContain(fixture.expect.duration);
        }

        const icon = quote.querySelector(".poph-reply-quote__icon");
        if (fixture.expect.icon === null) {
            expect(icon).toBeNull();
        } else {
            expect(icon).not.toBeNull();
        }

        const summary = replySummary(fixture.reply, "pt-BR", fixture.context);
        expect(line.style.getPropertyValue("--poph-reply-lines")).toBe(String(summary.lineClamp));

        const image = quote.querySelector(".poph-reply-quote__thumb-image");
        if (fixture.reply.thumbnail === null) {
            expect(image).toBeNull();
        } else {
            expect(image).not.toBeNull();
            expect(image?.getAttribute("src")).toBe(
                `data:${fixture.reply.thumbnail.mime};base64,${fixture.reply.thumbnail.data}`,
            );
        }

        const unavailable = fixture.expect.isUnavailable === true;
        expect(quote.classList.contains("poph-reply-quote--unavailable")).toBe(unavailable);
        if (unavailable) {
            expect(screen.queryByRole("button")).toBeNull();
        } else {
            const button = screen.getByRole("button");
            expect(button).toHaveAccessibleName(
                catalogText("pt-BR", "conversation.reply.quoteLabel", {
                    name: fixture.expect.name ?? "",
                    summary: summaryTextOfFixture(fixture),
                }),
            );
            fireEvent.click(button);
            expect(onJump).toHaveBeenCalledWith(fixture.reply);
        }
    });

    it("clamps long text to three lines and media text to two", () => {
        const longFixture = replyFixturesC.find((fixture) => fixture.rule === "C2");
        const photoFixture = replyFixturesC.find(
            (fixture) => fixture.rule === "C3" && fixture.reply.text !== null,
        );
        const documentFixture = replyFixturesC.find(
            (fixture) => fixture.rule === "C9" && fixture.reply.text === null,
        );
        expect(longFixture).toBeDefined();
        expect(photoFixture).toBeDefined();
        expect(documentFixture).toBeDefined();
        if (longFixture === undefined || photoFixture === undefined || documentFixture === undefined) {
            return;
        }
        const { container, rerender } = render(<ReplyQuote reply={longFixture.reply} />);
        const lineOf = () =>
            container.querySelector(".poph-reply-quote__line") as HTMLElement;
        expect(lineOf().style.getPropertyValue("--poph-reply-lines")).toBe("3");
        rerender(<ReplyQuote reply={photoFixture.reply} />);
        expect(lineOf().style.getPropertyValue("--poph-reply-lines")).toBe("2");
        rerender(<ReplyQuote reply={documentFixture.reply} />);
        expect(lineOf().style.getPropertyValue("--poph-reply-lines")).toBe("1");
    });

    it("shows the unavailable text in place of a missing original without a name", () => {
        const unavailable = replyFixturesC.find((fixture) => fixture.rule === "C13");
        expect(unavailable).toBeDefined();
        if (unavailable === undefined) return;
        const { container } = render(<ReplyQuote reply={unavailable.reply} onJump={vi.fn()} />);
        const quote = container.querySelector(".poph-reply-quote") as HTMLElement;
        expect(quote.classList.contains("poph-reply-quote--unavailable")).toBe(true);
        expect(quote.querySelector(".poph-reply-quote__name")).toBeNull();
        expect(quote.querySelector(".poph-reply-quote__line em")).toHaveTextContent(
            unavailable.expect.text,
        );
        expect(quote.querySelector(".poph-reply-quote__thumb")).toBeNull();
    });

    it("writes the duration without a dot for video and audio without caption", () => {
        const video = replyFixturesC.find(
            (fixture) => fixture.rule === "C4" && fixture.reply.text === null,
        );
        const voice = replyFixturesC.find((fixture) => fixture.rule === "C7");
        const audio = replyFixturesC.find((fixture) => fixture.rule === "C8");
        expect(video).toBeDefined();
        expect(voice).toBeDefined();
        expect(audio).toBeDefined();
        for (const fixture of [video, voice, audio]) {
            if (fixture === undefined) continue;
            const { container } = render(<ReplyQuote reply={fixture.reply} />);
            const duration = container.querySelector(".poph-reply-quote__duration") as HTMLElement;
            expect(duration.textContent).toBe(` ${fixture.expect.duration}`);
            expect(
                (container.querySelector(".poph-reply-quote__line") as HTMLElement).textContent,
            ).not.toContain(` · ${fixture.expect.duration}`);
        }
    });

    it("marks a video thumbnail with the play sign and keeps sticker whole", () => {
        const video = replyFixturesC.find(
            (fixture) =>
                fixture.rule === "C4" &&
                fixture.reply.text === null &&
                fixture.reply.thumbnail !== null,
        );
        const videoWithoutFrame = replyFixturesC.find(
            (fixture) =>
                fixture.rule === "C4" &&
                fixture.reply.text !== null &&
                fixture.reply.thumbnail === null,
        );
        const sticker = replyFixturesC.find((fixture) => fixture.rule === "C6");
        const gif = replyFixturesC.find((fixture) => fixture.rule === "C5");
        expect(video).toBeDefined();
        expect(videoWithoutFrame).toBeDefined();
        expect(sticker).toBeDefined();
        expect(gif).toBeDefined();
        if (
            video === undefined ||
            videoWithoutFrame === undefined ||
            sticker === undefined ||
            gif === undefined
        ) {
            return;
        }
        const { container, rerender } = render(<ReplyQuote reply={video.reply} />);
        expect(container.querySelector(".poph-reply-quote__play")).not.toBeNull();
        rerender(<ReplyQuote reply={videoWithoutFrame.reply} />);
        expect(container.querySelector(".poph-reply-quote__play")).toBeNull();
        expect(container.querySelector(".poph-reply-quote__thumb")).toBeNull();
        rerender(<ReplyQuote reply={sticker.reply} />);
        const stickerThumb = container.querySelector(".poph-reply-quote__thumb");
        expect(stickerThumb?.classList.contains("poph-reply-quote__thumb--sticker")).toBe(true);
        rerender(<ReplyQuote reply={gif.reply} />);
        expect(container.querySelector(".poph-reply-quote__play")).toBeNull();
        expect(container.querySelector(".poph-reply-quote__thumb")).not.toBeNull();
    });

    it("renders a static block without a jump handler", () => {
        const fixture = replyFixturesC[0];
        expect(fixture).toBeDefined();
        if (fixture === undefined) return;
        const { container } = render(<ReplyQuote reply={fixture.reply} />);
        expect(container.querySelector(".poph-reply-quote")).not.toBeNull();
        expect(container.querySelector("button")).toBeNull();
        expect(screen.queryByRole("button")).toBeNull();
    });
});

describe("reply quote block L rules", () => {
    it.each(replyFixturesL)("$rule $title", (fixture) => {
        const { container } = render(
            <ReplyQuote
                reply={fixture.reply}
                context={fixture.context}
                onJump={vi.fn()}
            />,
        );
        const quote = container.querySelector(".poph-reply-quote") as HTMLElement;
        expect(quote.dataset.authorToken).toBe(fixture.expectColorToken);
        const name = quote.querySelector(".poph-reply-quote__name");
        if (fixture.expectName === null) {
            expect(name).toBeNull();
        } else {
            expect(name).toHaveTextContent(fixture.expectName);
        }
    });
});

describe("reply quote styles", () => {
    it("keeps the block measured and flat with the shared tokens", async () => {
        const nodeFs = "node:fs";
        const { readFileSync } = await import(nodeFs);
        const css = readFileSync("src/styles/inbox-reply.css", "utf8");
        const tokens = readFileSync("src/styles/tokens.css", "utf8");
        const block = css.slice(css.indexOf(".poph-reply-quote {"), css.indexOf("}"));
        expect(block).toContain("grid-template-columns: 3px minmax(0, 1fr) auto");
        expect(block).toContain("min-width: 176px");
        expect(block).toContain("min-height: 44px");
        expect(block).toContain("border-radius: 8px");
        expect(block).toContain("border: 0");
        expect(block).toContain("background: var(--poph-reply-tile)");
        expect(block).not.toContain("box-shadow");
        expect(block).not.toContain("gradient");
        expect(css).toContain("--poph-reply-contact-ink");
        expect(css).toContain("--pop-surface-hover");
        expect(css).toContain("--pop-text-primary");
        expect(css).toContain("--pop-accent-soft");
        expect(css).toContain("width: 48px");
        expect(css).toContain("width: 36px");
        expect(css).toContain("padding: 6px 10px 6px 8px");
        expect(css).toContain("font-size: 12px");
        expect(css).toContain("line-height: 17px");
        expect(css).toContain("prefers-reduced-motion: reduce");
        expect(tokens).toContain("--poph-reply-contact-ink: #06b6d4");
        expect(tokens).toContain("--poph-reply-contact-ink: #0b5c72");
    });
});
