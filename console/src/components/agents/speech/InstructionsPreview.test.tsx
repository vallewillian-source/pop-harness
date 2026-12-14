import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ComponentProps } from "react";
import { describe, expect, it, vi } from "vitest";
import { InstructionsPreview } from "./InstructionsPreview";

const MARKDOWN = "# Beatriz\n\nHand-written instructions.";

function preview(
    overrides: Partial<ComponentProps<typeof InstructionsPreview>> = {},
) {
    return render(
        <InstructionsPreview
            markdown={MARKDOWN}
            refreshing={false}
            error={null}
            onRefresh={vi.fn()}
            {...overrides}
        />,
    );
}

describe("InstructionsPreview", () => {
    it("starts collapsed with the full markdown in the DOM and toggles expanded state", async () => {
        const view = preview();
        const body = view.container.querySelector(".poph-sp__preview-body");
        const toggle = screen.getByRole("button", { name: "Show full text" });

        expect(body).not.toBeNull();
        expect(body).toHaveClass("poph-sp__preview-body--collapsed");
        expect(toggle).toHaveAttribute("aria-expanded", "false");
        expect(toggle).toHaveAttribute("aria-controls", body?.id ?? "");
        expect(
            screen.getByRole("heading", { level: 2, name: "How the assistant reads it" }),
        ).toBeInTheDocument();
        expect(screen.getByRole("heading", { level: 3, name: "Beatriz" })).toBeInTheDocument();
        expect(screen.getByText("Matches last saved version")).toBeInTheDocument();
        expect(view.container.querySelector(".sofa-status-indicator")).toBeNull();

        await userEvent.click(toggle);

        const collapse = screen.getByRole("button", { name: "Collapse preview" });
        expect(collapse).toHaveAttribute("aria-expanded", "true");
        expect(collapse).toHaveAttribute("aria-controls", body?.id ?? "");
        expect(body).toHaveClass("poph-sp__preview-body--expanded");
        expect(body).not.toHaveClass("poph-sp__preview-body--collapsed");

        await userEvent.click(collapse);

        expect(screen.getByRole("button", { name: "Show full text" })).toHaveAttribute(
            "aria-expanded",
            "false",
        );
        expect(body).toHaveClass("poph-sp__preview-body--collapsed");
    });

    it("refreshes through the icon button with the accessible name", async () => {
        const onRefresh = vi.fn();
        preview({ onRefresh });

        const refresh = screen.getByRole("button", { name: "Refresh preview" });
        expect(refresh).toBeEnabled();

        await userEvent.click(refresh);

        expect(onRefresh).toHaveBeenCalledTimes(1);
    });

    it("disables the refresh icon button while refreshing", () => {
        preview({ refreshing: true });

        expect(screen.getByRole("button", { name: "Refresh preview" })).toBeDisabled();
    });

    it("hides the toggle when the markdown is empty and keeps the empty state", () => {
        preview({ markdown: "   " });

        expect(screen.queryByRole("button", { name: "Show full text" })).toBeNull();
        expect(
            screen.getByText(
                "Nothing composed yet. Save the instructions to see the preview here.",
            ),
        ).toBeInTheDocument();
    });

    it("keeps the error message visible", () => {
        preview({ error: "network down" });

        expect(screen.getByRole("alert")).toHaveTextContent(
            "Could not reload the preview: network down",
        );
    });
});
