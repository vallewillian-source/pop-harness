import type { UiConfig } from "../ui/config";

export function externalLoginAddress(
    config: UiConfig,
    origin: string,
    pathname: string,
    search: string,
): string | null {
    const base = config.login_url.trim();
    if (base === "") return null;
    const consoleUrl = encodeURIComponent(`${origin}${pathname}${search}`);
    return `${base}?${config.return_param}=${consoleUrl}`;
}

export function readFragmentToken(hash: string, tokenName: string): string | null {
    if (tokenName === "" || hash === "") return null;
    const raw = hash.startsWith("#") ? hash.slice(1) : hash;
    const prefix = `${tokenName}=`;
    for (const entry of raw.split("&")) {
        if (!entry.startsWith(prefix)) continue;
        const value = entry.slice(prefix.length);
        if (value === "") return null;
        try {
            return decodeURIComponent(value);
        } catch {
            return value;
        }
    }
    return null;
}

export function eraseFragment(): void {
    const { pathname, search, hash } = window.location;
    if (hash === "") return;
    window.history.replaceState(window.history.state, "", `${pathname}${search}`);
}
