import { afterEach, describe, expect, it, vi } from "vitest";
import { render, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import type { ReactNode } from "react";
import { ThemeProvider, THEME_STORAGE_KEY, type ConsoleTheme } from "../../ui/theme";
import { UiConfigProvider } from "../../ui/UiConfigProvider";
import { AccountLayout, HarnessLayout, ThemedImage } from "./AuthLayout";

const LOGO = { dark: "/brand/pop-harness-lockup-dark.svg", light: "/brand/pop-harness-lockup-light.svg" };
const THEMES: ConsoleTheme[] = ["light", "dark"];

function renderWithTheme(theme: ConsoleTheme, ui: ReactNode) {
    window.localStorage.setItem(THEME_STORAGE_KEY, theme);
    return render(
        <MemoryRouter>
            <ThemeProvider>{ui}</ThemeProvider>
        </MemoryRouter>,
    );
}

function sources(container: HTMLElement): string[] {
    return Array.from(container.querySelectorAll("img")).map((img) => img.getAttribute("src") ?? "");
}

function variantOf(src: string): ConsoleTheme {
    return src.includes("-light.") ? "light" : "dark";
}

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("themed artwork", () => {
    it("renders a single image with the variant of the active theme", () => {
        for (const theme of THEMES) {
            const view = renderWithTheme(
                theme,
                <ThemedImage source={LOGO} alt="POP Harness" className="poph-auth__logo" />,
            );

            const images = view.container.querySelectorAll("img");
            expect(images).toHaveLength(1);
            expect(images[0]?.getAttribute("src")).toBe(LOGO[theme]);
            view.unmount();
        }
    });

    it("renders one image per slot in the account layout", () => {
        for (const theme of THEMES) {
            const view = renderWithTheme(
                theme,
                <AccountLayout pitch="login">
                    <p>form</p>
                </AccountLayout>,
            );

            const srcs = sources(view.container);
            expect(srcs).toHaveLength(3);
            expect(new Set(srcs.map(variantOf))).toEqual(new Set([theme]));
            view.unmount();
        }
    });

    it("renders the logo of the installation in both slots of the account layout", async () => {
        vi.stubGlobal(
            "fetch",
            vi.fn(async () => ({
                ok: true,
                json: async () => ({ product_name: "Acme", logo_url: "https://example.test/logo.svg" }),
            })),
        );

        const view = renderWithTheme(
            "light",
            <UiConfigProvider>
                <AccountLayout pitch="login">
                    <p>form</p>
                </AccountLayout>
            </UiConfigProvider>,
        );

        await waitFor(() => {
            const logos = Array.from(view.container.querySelectorAll("img")).filter(
                (img) => img.getAttribute("src") === "https://example.test/logo.svg",
            );
            expect(logos).toHaveLength(2);
            expect(logos.every((img) => img.getAttribute("alt") === "Acme")).toBe(true);
        });
        view.unmount();
    });

    it("renders one image in the Harness layout", () => {
        for (const theme of THEMES) {
            const view = renderWithTheme(
                theme,
                <HarnessLayout>
                    <p>form</p>
                </HarnessLayout>,
            );

            const srcs = sources(view.container);
            expect(srcs).toHaveLength(1);
            expect(new Set(srcs.map(variantOf))).toEqual(new Set([theme]));
            view.unmount();
        }
    });
});
