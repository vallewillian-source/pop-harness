export const HARNESS_LOCKUP = {
    dark: "/brand/pop-harness-lockup-dark.svg",
    light: "/brand/pop-harness-lockup-light.svg",
};

export const HARNESS_SEAL = "/brand/pop-harness-seal.svg";
export const HARNESS_FAVICON = "/favicon.svg";
export const CONFIGURED_SEAL = "/brand/pop-atende-seal.png";

export type BrandIconLink = {
    rel: "icon" | "apple-touch-icon";
    type?: string;
    sizes?: string;
    href: string;
};

export const DEFAULT_BRAND_ICONS: readonly BrandIconLink[] = [
    { rel: "icon", type: "image/svg+xml", href: HARNESS_FAVICON },
    { rel: "icon", type: "image/x-icon", sizes: "16x16 32x32 48x48", href: "/favicon.ico" },
    { rel: "icon", type: "image/png", sizes: "192x192", href: "/icons/icon-192.png" },
    { rel: "apple-touch-icon", sizes: "180x180", href: "/icons/apple-touch-icon.png" },
];

export function brandSeal(logoUrl: string): string {
    return logoUrl === "" ? HARNESS_SEAL : CONFIGURED_SEAL;
}

export function brandIcons(logoUrl: string): readonly BrandIconLink[] {
    if (logoUrl === "") return DEFAULT_BRAND_ICONS;
    return [
        { rel: "icon", type: "image/png", href: CONFIGURED_SEAL },
        { rel: "apple-touch-icon", href: CONFIGURED_SEAL },
    ];
}

export function applyBrandIcons(logoUrl: string): void {
    if (typeof document === "undefined") return;
    const head = document.head;
    if (head === null) return;
    for (const link of Array.from(
        head.querySelectorAll('link[rel="icon"], link[rel="apple-touch-icon"]'),
    )) {
        link.remove();
    }
    for (const icon of brandIcons(logoUrl)) {
        const link = document.createElement("link");
        link.setAttribute("rel", icon.rel);
        if (icon.type !== undefined) link.setAttribute("type", icon.type);
        if (icon.sizes !== undefined) link.setAttribute("sizes", icon.sizes);
        link.setAttribute("href", icon.href);
        head.appendChild(link);
    }
}
