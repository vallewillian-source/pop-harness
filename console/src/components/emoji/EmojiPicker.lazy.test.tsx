import { describe, expect, it, vi } from "vitest";
import { render, waitFor } from "@testing-library/react";

const loader = vi.hoisted(() => vi.fn());

vi.mock("./emojiData", async (importOriginal) => {
    const actual = await importOriginal<typeof import("./emojiData")>();
    return {
        ...actual,
        loadEmojiData: () => {
            loader();
            return Promise.resolve({
                emojis: [],
                groups: [],
                byHexcode: new Map(),
            });
        },
    };
});

import { EmojiPicker } from "./EmojiPicker";

describe("emoji data lazy loading", () => {
    it("does not load the emoji dataset until the picker opens", async () => {
        const view = render(
            <EmojiPicker open={false} onOpenChange={vi.fn()} onSelect={vi.fn()} />,
        );
        expect(loader).not.toHaveBeenCalled();

        view.rerender(
            <EmojiPicker open={true} onOpenChange={vi.fn()} onSelect={vi.fn()} />,
        );
        await waitFor(() => expect(loader).toHaveBeenCalledTimes(1));
    });
});
