import { afterEach, describe, expect, it, vi } from "vitest";
import { render, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import type { ReactNode } from "react";
import { ThemeProvider, THEME_STORAGE_KEY, type ConsoleTheme } from "../../ui/theme";
import { UiConfigProvider } from "../../ui/UiConfigProvider";
import { translate } from "../../i18n";
import { AccountLayout, HarnessLayout, ThemedImage } from "./AuthLayout";

const LOGO = { dark: "/brand/pop-harness-lockup-dark.svg", light: "/brand/pop-harness-lockup-light.svg" };
const ILLUSTRATION = {
    dark: "/brand/auth-illustration-dark.png",
    light: "/brand/auth-illustration-light.png",
};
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
            expect(srcs).toEqual([LOGO[theme], ILLUSTRATION[theme], LOGO[theme]]);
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

    it("shows the legal footer with the company and the two legal links", () => {
        const view = renderWithTheme(
            "dark",
            <AccountLayout pitch="signup">
                <p>form</p>
            </AccountLayout>,
        );

        const footer = view.container.querySelector("footer.poph-auth__legal");
        expect(footer).not.toBeNull();
        expect(footer?.textContent).toContain(translate("login.legalCompany"));
        const links = Array.from(footer?.querySelectorAll("a") ?? []).map((link) => link.textContent);
        expect(links).toEqual([translate("login.legalTerms"), translate("login.legalPrivacy")]);
        view.unmount();
    });

    it("keeps the pitch headline on the lines the catalogue gives it", () => {
        const view = renderWithTheme(
            "dark",
            <AccountLayout pitch="signup">
                <p>form</p>
            </AccountLayout>,
        );

        expect(view.container.querySelectorAll(".poph-auth__headline br")).toHaveLength(
            translate("login.brandSignupTitleLead").split("\n").length - 1,
        );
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
            expect(srcs).toEqual([LOGO[theme]]);
            expect(new Set(srcs.map(variantOf))).toEqual(new Set([theme]));
            view.unmount();
        }
    });

    it("renders the configured logo in the Harness layout", async () => {
        vi.stubGlobal(
            "fetch",
            vi.fn(async () => ({
                ok: true,
                json: async () => ({ product_name: "Configured Brand", logo_url: "https://example.test/logo.svg" }),
            })),
        );

        const view = renderWithTheme(
            "dark",
            <UiConfigProvider>
                <HarnessLayout>
                    <p>form</p>
                </HarnessLayout>
            </UiConfigProvider>,
        );

        await waitFor(() => {
            const images = Array.from(view.container.querySelectorAll("img"));
            expect(images).toHaveLength(1);
            expect(images[0]?.getAttribute("src")).toBe("https://example.test/logo.svg");
            expect(images[0]?.getAttribute("alt")).toBe("Configured Brand");
        });
        view.unmount();
    });
});
