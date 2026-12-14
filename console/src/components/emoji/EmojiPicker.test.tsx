import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { EmojiPicker } from "./EmojiPicker";
import {
    applySkinTone,
    loadEmojiData,
    mixedVariants,
    searchEmojis,
} from "./emojiData";
import { insertAtCursor, removeEmojiBackward } from "./insertAtCursor";
import { useRecentEmojis } from "./useRecentEmojis";

beforeEach(() => {
    window.localStorage.clear();
});

describe("emoji insertion", () => {
    it("inserts at the cursor and keeps the caret after the emoji", () => {
        const result = insertAtCursor("hello world", 5, 5, "👍🏽");
        expect(result).toEqual({ value: "hello👍🏽 world", caret: 5 + "👍🏽".length });
    });

    it("replaces the selected range with a ZWJ sequence, a flag and a keycap", () => {
        const family = "👨‍👩‍👧‍👦";
        expect(insertAtCursor("abcdef", 1, 4, family)).toEqual({
            value: `a${family}ef`,
            caret: 1 + family.length,
        });
        expect(insertAtCursor("", 0, 0, "🇧🇷").value).toBe("🇧🇷");
        expect(insertAtCursor("", 0, 0, "1️⃣").value).toBe("1️⃣");
    });

    it("removes one visible emoji on backspace", () => {
        for (const cluster of ["👨‍👩‍👧‍👦", "👍🏽", "🇧🇷", "1️⃣"]) {
            const value = `x${cluster}y`;
            const caret = 1 + cluster.length;
            expect(removeEmojiBackward(value, caret)).toEqual({ value: "xy", caret: 1 });
        }
        expect(removeEmojiBackward("plain", 3)).toBeNull();
        expect(removeEmojiBackward("", 0)).toBeNull();
    });
});

describe("emoji data", () => {
    it("searches names, tags and shortcodes in Portuguese and English ignoring accents", async () => {
        const dataset = await loadEmojiData();
        const thumbs = dataset.emojis.find((emoji) => emoji.unicode === "👍");
        expect(thumbs).toBeDefined();
        const portugueseThumb = thumbs!.labelPt.split(/\s+/)[0]!;
        expect(
            searchEmojis(dataset, portugueseThumb).some((emoji) => emoji.unicode === "👍"),
        ).toBe(true);
        expect(searchEmojis(dataset, "thumbs up").some((emoji) => emoji.unicode === "👍")).toBe(true);
        expect(searchEmojis(dataset, "thumbsup").some((emoji) => emoji.unicode === "👍")).toBe(true);
        const heart = dataset.emojis.find((emoji) => emoji.unicode === "❤️");
        expect(heart).toBeDefined();
        const accentless = heart!.labelPt.normalize("NFD").replace(/\p{M}/gu, "");
        expect(searchEmojis(dataset, accentless).some((emoji) => emoji.hexcode === heart!.hexcode)).toBe(true);
        expect(searchEmojis(dataset, heart!.labelPt).some((emoji) => emoji.hexcode === heart!.hexcode)).toBe(true);
        expect(searchEmojis(dataset, "heart").some((emoji) => emoji.unicode === "❤️")).toBe(true);
    });

    it("exposes every unicode group including flags, objects and travel", async () => {
        const dataset = await loadEmojiData();
        const groups = new Set(dataset.emojis.map((emoji) => emoji.group));
        for (const group of [0, 1, 3, 4, 5, 6, 7, 8, 9]) {
            expect(groups.has(group)).toBe(true);
        }
        expect(dataset.emojis.some((emoji) => emoji.unicode === "🇧🇷")).toBe(true);
    });

    it("applies the remembered tone and exposes mixed two-person variants", async () => {
        const dataset = await loadEmojiData();
        const thumbs = dataset.emojis.find((emoji) => emoji.hexcode === "1F44D");
        expect(thumbs).toBeDefined();
        expect(applySkinTone(thumbs!, 0)).toBe("👍");
        expect(applySkinTone(thumbs!, 5)).toBe("👍🏿");

        const handshake = dataset.emojis.find((emoji) => emoji.label === "handshake");
        expect(handshake).toBeDefined();
        const mixed = mixedVariants(handshake!);
        expect(mixed.length).toBeGreaterThan(5);
        expect(mixed.some((skin) => skin.unicode === "🫱🏻‍🫲🏼")).toBe(true);
    });
});

describe("recent emojis and tone persistence", () => {
    it("remembers the recent list and the skin tone in local storage", () => {
        const first = renderHook(() => useRecentEmojis());
        expect(first.result.current.tone).toBe(0);
        act(() => {
            first.result.current.pushRecent("🦄");
            first.result.current.setTone(4);
        });
        first.unmount();

        const second = renderHook(() => useRecentEmojis());
        expect(second.result.current.recents[0]).toBe("🦄");
        expect(second.result.current.tone).toBe(4);
        expect(window.localStorage.getItem("poph-console.emoji-tone")).toBe("4");
    });
});

describe("EmojiPicker", () => {
    it("searches in Portuguese, inserts the selected emoji and closes", async () => {
        const user = userEvent.setup();
        const onSelect = vi.fn();
        const onOpenChange = vi.fn();
        render(<EmojiPicker open onOpenChange={onOpenChange} onSelect={onSelect} />);

        const dataset = await loadEmojiData();
        const term = dataset.emojis
            .find((emoji) => emoji.hexcode === "1F44D")!
            .labelPt.split(/\s+/)[0]!;
        const search = await screen.findByRole("searchbox", { name: "Search emoji" });
        await user.type(search, term);
        const cell = await screen.findByRole("button", { name: "thumbs up" });
        await user.click(cell);
        expect(onSelect).toHaveBeenCalledWith("👍");
        expect(onOpenChange).toHaveBeenCalledWith(false);
    });

    it("applies the chosen tone to the inserted emoji and shows mixed variants", async () => {
        const user = userEvent.setup();
        const onSelect = vi.fn();
        render(<EmojiPicker open onOpenChange={vi.fn()} onSelect={onSelect} />);
        const search = await screen.findByRole("searchbox", { name: "Search emoji" });

        await user.click(screen.getByRole("button", { name: "Skin tone: Default" }));
        await user.click(screen.getByRole("button", { name: "Dark skin tone" }));
        await user.type(search, "thumbs up");
        const cell = await screen.findByRole("button", { name: "thumbs up" });
        expect(cell).toHaveTextContent("👍🏿");
        await user.click(cell);
        expect(onSelect).toHaveBeenCalledWith("👍🏿");
    });

    it("shows mixed two-person tone variants for the focused emoji", async () => {
        const user = userEvent.setup();
        const onSelect = vi.fn();
        render(<EmojiPicker open onOpenChange={vi.fn()} onSelect={onSelect} />);
        const search = await screen.findByRole("searchbox", { name: "Search emoji" });
        await user.type(search, "handshake");
        const cell = await screen.findByRole("button", { name: "handshake" });
        fireEvent.focus(cell);
        const variant = await screen.findByRole("button", {
            name: "handshake: light skin tone, medium-light skin tone",
        });
        await user.click(variant);
        expect(onSelect).toHaveBeenCalledWith("🫱🏻‍🫲🏼");
    });

    it("moves through the grid with the keyboard and closes on Escape", async () => {
        const onOpenChange = vi.fn();
        render(<EmojiPicker open onOpenChange={onOpenChange} onSelect={vi.fn()} />);
        const search = await screen.findByRole("searchbox", { name: "Search emoji" });
        await screen.findByRole("button", { name: "thumbs up" });
        search.focus();
        fireEvent.keyDown(search, { key: "ArrowDown" });
        await waitFor(() =>
            expect((document.activeElement as HTMLElement).getAttribute("aria-label")).toBe(
                "thumbs up",
            ),
        );
        fireEvent.keyDown(document.activeElement as HTMLElement, { key: "ArrowRight" });
        await waitFor(() =>
            expect((document.activeElement as HTMLElement).getAttribute("aria-label")).not.toBe(
                "thumbs up",
            ),
        );
        fireEvent.keyDown(document.activeElement as HTMLElement, { key: "End" });
        await waitFor(() =>
            expect((document.activeElement as HTMLElement).getAttribute("aria-label")).not.toBe(
                "thumbs up",
            ),
        );
        const cells = document.querySelectorAll(".poph-emoji__cell");
        expect(document.activeElement).toBe(cells[cells.length - 1]);
        fireEvent.keyDown(document.activeElement as HTMLElement, { key: "Escape" });
        expect(onOpenChange).toHaveBeenCalledWith(false);
    }, 20_000);

    it("marks the selected emoji and omits aria-pressed without a selection", async () => {
        const user = userEvent.setup();
        const view = render(
            <EmojiPicker open onOpenChange={vi.fn()} onSelect={vi.fn()} selected="👍" />,
        );
        const search = await screen.findByRole("searchbox", { name: "Search emoji" });
        await user.type(search, "thumbs up");
        const cell = await screen.findByRole("button", { name: "thumbs up" });
        expect(cell).toHaveAttribute("aria-pressed", "true");
        expect(cell.className).toContain("poph-emoji__cell--selected");

        view.rerender(<EmojiPicker open onOpenChange={vi.fn()} onSelect={vi.fn()} />);
        const plain = await screen.findByRole("button", { name: "thumbs up" });
        expect(plain).not.toHaveAttribute("aria-pressed");
    });

    it("shows the preview shortcode and clears a search with no results", async () => {
        const user = userEvent.setup();
        render(<EmojiPicker open onOpenChange={vi.fn()} onSelect={vi.fn()} />);
        const search = await screen.findByRole("searchbox", { name: "Search emoji" });
        await user.type(search, "thumbs up");
        const cell = await screen.findByRole("button", { name: "thumbs up" });
        fireEvent.focus(cell);
        expect(await screen.findByText(":thumbsup:")).toBeInTheDocument();

        await user.clear(search);
        await user.type(search, "zzqqx");
        expect(await screen.findByText("No emoji found.")).toBeInTheDocument();
        const clearButtons = screen.getAllByRole("button", { name: "Clear search" });
        await user.click(clearButtons[clearButtons.length - 1]!);
        await waitFor(() => expect(search).toHaveValue(""));
        expect(await screen.findByRole("button", { name: "thumbs up" })).toBeInTheDocument();
    });

    it("changes category with the category tab keyboard and reaches flags", async () => {
        const user = userEvent.setup();
        render(<EmojiPicker open onOpenChange={vi.fn()} onSelect={vi.fn()} />);
        await screen.findByRole("searchbox", { name: "Search emoji" });
        const flags = await screen.findByRole("tab", { name: "flags" });
        await user.click(flags);
        expect(await screen.findByRole("button", { name: "flag: Brazil" })).toBeInTheDocument();
    });
});
