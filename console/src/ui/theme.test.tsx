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

    it("resolves the light status and identity tokens on the mounted tree", async () => {
        const nodeFs = "node:fs";
        const { readFileSync } = await import(nodeFs);
        const tokensCss = readFileSync("src/styles/tokens.css", "utf8");
        const style = document.createElement("style");
        style.textContent = tokensCss;
        document.head.append(style);

        build();
        fireEvent.click(screen.getByRole("button", { name: "Set light" }));

        const computed = getComputedStyle(document.documentElement);

        expect(computed.getPropertyValue("--pop-success-soft").trim()).toBe("rgb(210, 232, 218)");
        expect(computed.getPropertyValue("--pop-success-line").trim()).toBe("#86b89b");
        expect(computed.getPropertyValue("--pop-danger-soft").trim()).toBe("#f0d9db");
        expect(computed.getPropertyValue("--pop-danger-line").trim()).toBe("#d8a9af");
        expect(computed.getPropertyValue("--pop-danger-fill").trim()).toBe("#c24a4a");
        expect(computed.getPropertyValue("--pop-danger-fill-hover").trim()).toBe("#b03d3d");
        expect(computed.getPropertyValue("--pop-warn-soft").trim()).toBe("#eedcbb");
        expect(computed.getPropertyValue("--pop-warn-line").trim()).toBe("#d9b163");
        expect(computed.getPropertyValue("--pop-warn-text").trim()).toBe("#6e4806");
        expect(computed.getPropertyValue("--pop-info-soft").trim()).toBe("#d9e3f7");
        expect(computed.getPropertyValue("--pop-info-strong").trim()).toBe("#1e4fcf");
        expect(computed.getPropertyValue("--pop-info-line").trim()).toBe("#b7c6ee");
        expect(computed.getPropertyValue("--pop-identity-teal").trim()).toBe("#0f766e");
        expect(computed.getPropertyValue("--pop-identity-agents").trim()).toBe("#1d4ed8");
        expect(computed.getPropertyValue("--pop-identity-members").trim()).toBe("#7e22ce");
        expect(computed.getPropertyValue("--pop-identity-clients").trim()).toBe("#0e7490");
        expect(computed.getPropertyValue("--pop-on-identity").trim()).toBe("#ffffff");
        expect(computed.getPropertyValue("--poph-accent").trim()).toBe("#f5a623");
        expect(computed.getPropertyValue("--poph-accent-ink").trim()).toBe("#6e4806");

        style.remove();
    });

    it("publishes the Claro V2 role aliases in the light theme", async () => {
        const nodeFs = "node:fs";
        const { readFileSync } = await import(nodeFs);
        const tokensCss = readFileSync("src/styles/tokens.css", "utf8");
        const style = document.createElement("style");
        style.textContent = tokensCss;
        document.head.append(style);

        build();
        fireEvent.click(screen.getByRole("button", { name: "Set light" }));

        const computed = getComputedStyle(document.documentElement);

        expect(computed.getPropertyValue("--poph-rail-bg").trim()).toBe("#ced5dc");
        expect(computed.getPropertyValue("--poph-topbar-bg").trim()).toBe("#ced5dc");
        expect(computed.getPropertyValue("--poph-danger").trim()).toBe("#a61d1d");
        expect(computed.getPropertyValue("--pop-surface-panel").trim()).toBe("#ced5dc");
        expect(computed.getPropertyValue("--pop-surface-card").trim()).toBe("#c2cad2");
        expect(computed.getPropertyValue("--pop-surface-card-tile").trim()).toBe("#ced5dc");
        expect(computed.getPropertyValue("--pop-surface-card-control").trim()).toBe("#ced5dc");
        expect(computed.getPropertyValue("--pop-surface-panel-field").trim()).toBe("#c2cad2");
        expect(computed.getPropertyValue("--pop-surface-panel-active").trim()).toBe("#c2cad2");
        expect(computed.getPropertyValue("--pop-surface-panel-chip").trim()).toBe("#ced5dc");
        expect(computed.getPropertyValue("--pop-text-muted-card").trim()).toBe("#434a52");
        expect(computed.getPropertyValue("--pop-success-text-card").trim()).toBe("#0d5430");

        style.remove();
    });

    it("keeps the dark surface and danger tokens unchanged", async () => {
        const nodeFs = "node:fs";
        const { readFileSync } = await import(nodeFs);
        const tokensCss = readFileSync("src/styles/tokens.css", "utf8");
        const style = document.createElement("style");
        style.textContent = tokensCss;
        document.head.append(style);

        build();

        const computed = getComputedStyle(document.documentElement);

        expect(computed.getPropertyValue("--poph-rail-bg").trim()).toBe("#101214");
        expect(computed.getPropertyValue("--poph-topbar-bg").trim()).toBe("#1c1f22");
        expect(computed.getPropertyValue("--poph-danger").trim()).toBe("#f28b8b");
        expect(computed.getPropertyValue("--pop-surface-raised").trim()).toBe("");
        expect(computed.getPropertyValue("--pop-surface-panel").trim()).toBe("");

        style.remove();
    });

    it("keeps the amber text token identical to the fill token in the dark theme", async () => {
        const nodeFs = "node:fs";
        const { readFileSync } = await import(nodeFs);
        const tokensCss = readFileSync("src/styles/tokens.css", "utf8");
        const style = document.createElement("style");
        style.textContent = tokensCss;
        document.head.append(style);

        build();

        const computed = getComputedStyle(document.documentElement);

        expect(computed.getPropertyValue("--poph-accent").trim()).toBe("#f5a623");
        expect(computed.getPropertyValue("--poph-accent-ink").trim()).toBe("#f5a623");

        style.remove();
    });
});
