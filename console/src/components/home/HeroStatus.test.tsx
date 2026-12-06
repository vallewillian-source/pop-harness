import { describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { HeroStatus } from "./HeroStatus";

function props(tone: "success" | "attention" | "empty") {
    return {
        tone,
        title: "Your support is live",
        body: "AI connected · 1 active assistant",
        tag: "All set",
        action: "Open Conversations",
        onAction: vi.fn(),
        onDismiss: vi.fn(),
        dismissLabel: "Close for good",
    };
}

describe("HeroStatus", () => {
    it("shows the dismiss button only on the green hero and reports the click", async () => {
        const user = userEvent.setup();
        const live = props("success");
        render(<HeroStatus {...live} />);

        const dismiss = screen.getByRole("button", { name: "Close for good" });
        await user.click(dismiss);

        expect(live.onDismiss).toHaveBeenCalledTimes(1);
        expect(document.querySelector(".poph-hm-hero--success")).not.toBeNull();
    });

    it("never shows the dismiss button on the amber hero", () => {
        render(<HeroStatus {...props("attention")} />);
        expect(screen.queryByRole("button", { name: "Close for good" })).toBeNull();
        expect(document.querySelector(".poph-hm-hero--attention")).not.toBeNull();
    });

    it("never shows the dismiss button on the empty hero", () => {
        render(<HeroStatus {...props("empty")} />);
        expect(screen.queryByRole("button", { name: "Close for good" })).toBeNull();
        expect(document.querySelector(".poph-hm-hero--empty")).not.toBeNull();
    });
});
