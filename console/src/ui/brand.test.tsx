import { render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
    applyBrandIcons,
    brandIcons,
    brandSeal,
    CONFIGURED_SEAL,
    DEFAULT_BRAND_ICONS,
    HARNESS_FAVICON,
    HARNESS_SEAL,
} from "./brand";
import { DEFAULT_UI_CONFIG, type UiConfig } from "./config";
import { UiConfigProvider } from "./UiConfigProvider";

const CONFIGURED_LOGO = "https://cdn.example.test/brand/configured-lockup.svg";

function installDefaultIconLinks(): void {
    for (const link of Array.from(
        document.head.querySelectorAll('link[rel="icon"], link[rel="apple-touch-icon"]'),
    )) {
        link.remove();
    }
    for (const icon of DEFAULT_BRAND_ICONS) {
        const link = document.createElement("link");
        link.setAttribute("rel", icon.rel);
        if (icon.type !== undefined) link.setAttribute("type", icon.type);
        if (icon.sizes !== undefined) link.setAttribute("sizes", icon.sizes);
        link.setAttribute("href", icon.href);
        document.head.appendChild(link);
    }
}

function iconLinks(): HTMLLinkElement[] {
    return Array.from(
        document.head.querySelectorAll<HTMLLinkElement>('link[rel="icon"], link[rel="apple-touch-icon"]'),
    );
}

beforeEach(() => {
    installDefaultIconLinks();
});

afterEach(() => {
    vi.unstubAllGlobals();
    installDefaultIconLinks();
});

describe("brand resolution", () => {
    it("uses the POP Harness seal and favicon when no logo is configured", () => {
        expect(brandSeal("")).toBe(HARNESS_SEAL);
        expect(brandIcons("")).toEqual(DEFAULT_BRAND_ICONS);
        expect(brandIcons("")[0]?.href).toBe(HARNESS_FAVICON);
    });

    it("uses the bundled configured-brand seal when a logo is configured", () => {
        expect(brandSeal(CONFIGURED_LOGO)).toBe(CONFIGURED_SEAL);
        expect(brandIcons(CONFIGURED_LOGO)).toEqual([
            { rel: "icon", type: "image/png", href: CONFIGURED_SEAL },
            { rel: "apple-touch-icon", href: CONFIGURED_SEAL },
        ]);
    });
});

describe("applyBrandIcons", () => {
    it("keeps the POP Harness favicon links without a configured logo", () => {
        applyBrandIcons("");

        expect(iconLinks().map((link) => link.getAttribute("href"))).toEqual([
            "/favicon.svg",
            "/favicon.ico",
            "/icons/icon-192.png",
            "/icons/apple-touch-icon.png",
        ]);
        expect(iconLinks().every((link) => link.getAttribute("href") !== CONFIGURED_SEAL)).toBe(
            true,
        );
    });

    it("points the tab icon and the touch icon at the configured brand seal", () => {
        applyBrandIcons(CONFIGURED_LOGO);

        const links = iconLinks();
        expect(links.map((link) => link.getAttribute("rel"))).toEqual([
            "icon",
            "apple-touch-icon",
        ]);
        expect(links.every((link) => link.getAttribute("href") === CONFIGURED_SEAL)).toBe(true);
        expect(links.some((link) => link.getAttribute("href") === HARNESS_FAVICON)).toBe(false);
    });
});

describe("UiConfigProvider brand icons", () => {
    function serve(config: UiConfig) {
        vi.stubGlobal(
            "fetch",
            vi.fn(async () => new Response(JSON.stringify(config), { status: 200 })),
        );
    }

    it("keeps the POP Harness favicon when ui-config has no logo", async () => {
        serve({ ...DEFAULT_UI_CONFIG, logo_url: "" });

        render(
            <UiConfigProvider>
                <p>console</p>
            </UiConfigProvider>,
        );

        await waitFor(() =>
            expect(iconLinks().map((link) => link.getAttribute("href"))).toContain(
                HARNESS_FAVICON,
            ),
        );
        expect(iconLinks().some((link) => link.getAttribute("href") === CONFIGURED_SEAL)).toBe(
            false,
        );
    });

    it("applies the configured brand favicon when ui-config sets a logo", async () => {
        serve({ ...DEFAULT_UI_CONFIG, product_name: "Configured Brand", logo_url: CONFIGURED_LOGO });

        render(
            <UiConfigProvider>
                <p>console</p>
            </UiConfigProvider>,
        );

        await waitFor(() =>
            expect(iconLinks().map((link) => link.getAttribute("href"))).toEqual([
                CONFIGURED_SEAL,
                CONFIGURED_SEAL,
            ]),
        );
        expect(iconLinks().some((link) => link.getAttribute("href") === HARNESS_FAVICON)).toBe(
            false,
        );
    });
});
