export type ContentRole = "local" | "remote" | "popup";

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

export function buildWebPreferences(role: ContentRole, preloadPath: string | null): HardenedWebPreferences {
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
        if (typeof preloadPath !== "string" || preloadPath.trim() === "") {
            throw new Error("Local content requires a preload path");
        }
        return { ...base, preload: preloadPath };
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
        webPreferences: buildWebPreferences("popup", null),
    };
}
