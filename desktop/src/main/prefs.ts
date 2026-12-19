export type ContentRole = "local" | "remote" | "popup";

export type PreloadPaths = {
    desktop: string | null;
    consoleHost: string | null;
};

export type HardenedWebPreferences = {
    contextIsolation: true;
    nodeIntegration: false;
    sandbox: true;
    webviewTag: false;
    navigateOnDragDrop: false;
    allowRunningInsecureContent: false;
    webSecurity: true;
    spellcheck: boolean;
    preload?: string;
};

function requirePreloadPath(value: string | null, message: string): string {
    if (typeof value !== "string" || value.trim() === "") {
        throw new Error(message);
    }
    return value;
}

export function buildWebPreferences(role: ContentRole, paths: PreloadPaths): HardenedWebPreferences {
    const base: HardenedWebPreferences = {
        contextIsolation: true,
        nodeIntegration: false,
        sandbox: true,
        webviewTag: false,
        navigateOnDragDrop: false,
        allowRunningInsecureContent: false,
        webSecurity: true,
        spellcheck: true,
    };
    if (role === "local") {
        return {
            ...base,
            preload: requirePreloadPath(paths.desktop, "Local content requires a preload path"),
        };
    }
    if (role === "remote") {
        return {
            ...base,
            preload: requirePreloadPath(paths.consoleHost, "Remote content requires a console-host preload path"),
        };
    }
    return base;
}

export type PopupWindowOptions = {
    show: true;
    width: number;
    height: number;
    autoHideMenuBar: boolean;
    backgroundColor: string;
    webPreferences: HardenedWebPreferences;
};

export function buildPopupWindowOptions(backgroundColor: string): PopupWindowOptions {
    return {
        show: true,
        width: 1024,
        height: 768,
        autoHideMenuBar: true,
        backgroundColor,
        webPreferences: buildWebPreferences("popup", { desktop: null, consoleHost: null }),
    };
}
