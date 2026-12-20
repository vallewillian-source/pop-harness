export const APP_SCHEME = "app";
export const APP_HOST = "local";
export const APP_ORIGIN = `${APP_SCHEME}://${APP_HOST}`;

export const APP_PAGE_FILES = {
    connect: "connect.html",
    offline: "offline.html",
    setup: "setup.html",
    localServer: "local-server.html",
} as const;

export type AppPage = keyof typeof APP_PAGE_FILES;

export const APP_PAGE_URLS: Record<AppPage, string> = {
    connect: `${APP_ORIGIN}/${APP_PAGE_FILES.connect}`,
    offline: `${APP_ORIGIN}/${APP_PAGE_FILES.offline}`,
    setup: `${APP_ORIGIN}/${APP_PAGE_FILES.setup}`,
    localServer: `${APP_ORIGIN}/${APP_PAGE_FILES.localServer}`,
};

export const APP_CONTENT_SECURITY_POLICY =
    "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'none'";

export const PROBE_TIMEOUT_MS = 5_000;
export const OFFLINE_RETRY_INTERVAL_MS = 10_000;

export const WINDOW_DEFAULT_WIDTH = 1440;
export const WINDOW_DEFAULT_HEIGHT = 900;
export const WINDOW_MIN_WIDTH = 960;
export const WINDOW_MIN_HEIGHT = 640;

export const THEME_DARK_BACKGROUND = "#151719";
export const THEME_LIGHT_BACKGROUND = "#ffffff";

export const USER_AGENT_TOKEN = "PopHarnessDesktop";

export const MENU_LABELS = {
    changeServer: "Change server…",
    localServer: "Local server…",
    toggleDeveloperTools: "Toggle Developer Tools",
} as const;

export function appPageUrl(page: AppPage): string {
    return APP_PAGE_URLS[page];
}

export function appPageFromPathname(pathname: string): AppPage | null {
    for (const page of Object.keys(APP_PAGE_FILES) as AppPage[]) {
        if (pathname === `/${APP_PAGE_FILES[page]}`) {
            return page;
        }
    }
    return null;
}

export function isAppPageUrl(value: string): boolean {
    let parsed: URL;
    try {
        parsed = new URL(value);
    } catch {
        return false;
    }
    if (parsed.protocol !== `${APP_SCHEME}:` || parsed.host !== APP_HOST) {
        return false;
    }
    if (parsed.username !== "" || parsed.password !== "") {
        return false;
    }
    return appPageFromPathname(parsed.pathname) !== null;
}

export function isAppOriginUrl(value: string, appOrigin: string = APP_ORIGIN): boolean {
    let parsed: URL;
    try {
        parsed = new URL(value);
    } catch {
        return false;
    }
    if (parsed.protocol !== `${APP_SCHEME}:`) {
        return false;
    }
    if (parsed.username !== "" || parsed.password !== "") {
        return false;
    }
    return `${parsed.protocol}//${parsed.host}` === appOrigin;
}
