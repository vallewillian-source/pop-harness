import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { MiniButton } from "./MiniButton";

describe("MiniButton", () => {
    it("renders a SofaUI button with the mini class and keeps the variant", () => {
        const onClick = vi.fn();
        render(
            <MiniButton variant="primary" className="extra" onClick={onClick}>
                Go
            </MiniButton>,
        );

        const button = screen.getByRole("button", { name: "Go" });
        expect(button).toHaveClass("sofa-button", "sofa-button--primary", "poph-button-mini", "extra");
        fireEvent.click(button);
        expect(onClick).toHaveBeenCalledTimes(1);
    });
});
