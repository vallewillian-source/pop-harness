import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { ThemeProvider, THEME_STORAGE_KEY, useTheme } from "./theme";

function Probe() {
    const { theme, setTheme, toggleTheme } = useTheme();
    return (
        <div>
            <span data-testid="theme">{theme}</span>
            <button type="button" onClick={() => setTheme("light")}>
                Set light
            </button>
            <button type="button" onClick={() => setTheme("dark")}>
                Set dark
            </button>
            <button type="button" onClick={toggleTheme}>
                Toggle theme
            </button>
        </div>
    );
}

function build() {
    return render(
        <ThemeProvider>
            <Probe />
        </ThemeProvider>,
    );
}

beforeEach(() => {
    window.localStorage.removeItem(THEME_STORAGE_KEY);
    document.documentElement.removeAttribute("data-theme");
    document.documentElement.style.colorScheme = "";
});

afterEach(() => {
    window.localStorage.removeItem(THEME_STORAGE_KEY);
    document.documentElement.removeAttribute("data-theme");
    document.documentElement.style.colorScheme = "";
});

describe("theme provider", () => {
    it("defaults to dark and applies it to the document", () => {
        build();

        expect(screen.getByTestId("theme")).toHaveTextContent("dark");
        expect(document.documentElement).toHaveAttribute("data-theme", "dark");
        expect(document.documentElement.style.colorScheme).toBe("dark");
    });

    it("reads the persisted light theme on mount", () => {
        window.localStorage.setItem(THEME_STORAGE_KEY, "light");

        build();

        expect(screen.getByTestId("theme")).toHaveTextContent("light");
        expect(document.documentElement).toHaveAttribute("data-theme", "light");
        expect(document.documentElement.style.colorScheme).toBe("light");
    });

    it("persists the chosen theme and restores it after a remount", () => {
        const first = build();

        fireEvent.click(screen.getByRole("button", { name: "Set light" }));

        expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("light");
        expect(document.documentElement).toHaveAttribute("data-theme", "light");
        expect(document.documentElement.style.colorScheme).toBe("light");

        first.unmount();
        build();

        expect(screen.getByTestId("theme")).toHaveTextContent("light");
        expect(document.documentElement).toHaveAttribute("data-theme", "light");
    });

    it("toggles between light and dark", () => {
        build();

        fireEvent.click(screen.getByRole("button", { name: "Toggle theme" }));
        expect(screen.getByTestId("theme")).toHaveTextContent("light");
        expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("light");

        fireEvent.click(screen.getByRole("button", { name: "Toggle theme" }));
        expect(screen.getByTestId("theme")).toHaveTextContent("dark");
        expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("dark");
        expect(document.documentElement).toHaveAttribute("data-theme", "dark");
    });

    it("refuses an unknown stored value and stays dark", () => {
        window.localStorage.setItem(THEME_STORAGE_KEY, "sepia");

        build();

        expect(screen.getByTestId("theme")).toHaveTextContent("dark");
        expect(document.documentElement).toHaveAttribute("data-theme", "dark");
    });
});
