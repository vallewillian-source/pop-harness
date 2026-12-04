import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { BrandMark } from "./BrandMark";

describe("BrandMark", () => {
    it("renders the logo image with the product name as alt text", () => {
        render(
            <BrandMark name="POP Harness" logoUrl="https://example.com/logo.svg" />,
        );

        const image = screen.getByRole("img", { name: "POP Harness" });
        expect(image.tagName).toBe("IMG");
        expect(image).toHaveAttribute("src", "https://example.com/logo.svg");
        expect(screen.queryByText("P")).toBeNull();
    });

    it("renders the uppercased monogram followed by the name without a logo", () => {
        render(<BrandMark name="acme ops" />);

        expect(screen.queryByRole("img")).toBeNull();
        expect(screen.getByText("A")).toHaveAttribute("aria-hidden", "true");
        expect(screen.getByText("acme ops")).toBeInTheDocument();
    });

    it("treats an empty logo URL as no logo", () => {
        render(<BrandMark name="POP Harness" logoUrl="" />);

        expect(screen.queryByRole("img")).toBeNull();
        expect(screen.getByText("P")).toBeInTheDocument();
        expect(screen.getByText("POP Harness")).toBeInTheDocument();
    });

    it("omits the monogram when showMonogram is false", () => {
        render(<BrandMark name="POP Harness" showMonogram={false} />);

        expect(document.querySelector(".poph-brand__monogram")).toBeNull();
        expect(screen.getByText("POP Harness")).toBeInTheDocument();
    });

    it("still renders the logo when showMonogram is false", () => {
        render(
            <BrandMark
                name="POP Harness"
                logoUrl="https://example.com/logo.svg"
                showMonogram={false}
            />,
        );

        expect(screen.getByRole("img", { name: "POP Harness" })).toHaveAttribute(
            "src",
            "https://example.com/logo.svg",
        );
        expect(document.querySelector(".poph-brand__monogram")).toBeNull();
    });

    it("forwards the className to the rendered mark", () => {
        const { rerender } = render(
            <BrandMark name="POP Harness" className="custom-mark" />,
        );
        expect(screen.getByText("POP Harness").parentElement).toHaveClass(
            "poph-brand",
            "custom-mark",
        );

        rerender(
            <BrandMark
                name="POP Harness"
                logoUrl="https://example.com/logo.svg"
                className="custom-mark"
            />,
        );
        expect(screen.getByRole("img", { name: "POP Harness" })).toHaveClass(
            "poph-brand__logo",
            "custom-mark",
        );
    });
});
