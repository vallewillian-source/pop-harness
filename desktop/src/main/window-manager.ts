import {
    appPageUrl,
    WINDOW_MIN_HEIGHT,
    WINDOW_MIN_WIDTH,
    type AppPage,
} from "./constants.js";
import { chooseInitialBounds, type Rect, type WindowBounds } from "./geometry.js";
import { buildWebPreferences, type HardenedWebPreferences } from "./prefs.js";
import type { WindowState } from "./settings-store.js";

export type WindowCreateOptions = {
    width: number;
    height: number;
    x: number;
    y: number;
    minWidth: number;
    minHeight: number;
    show: false;
    backgroundColor: string;
    autoHideMenuBar: boolean;
    webPreferences: HardenedWebPreferences;
};

export type ViewCreateOptions = {
    webPreferences: HardenedWebPreferences;
};

export interface ViewLike {
    setBounds(bounds: Rect): void;
    loadURL(url: string): Promise<void>;
    close(): void;
    onDidFinishLoad(listener: () => void): void;
    onDidFailLoad(listener: (errorCode: number, errorDescription: string, url: string, isMainFrame: boolean) => void): void;
    onPageTitleUpdated(listener: (title: string, explicitSet: boolean) => void): void;
}

export interface CloseEventLike {
    preventDefault(): void;
}

export interface WindowLike {
    loadURL(url: string): Promise<void>;
    onReadyToShow(listener: () => void): void;
    onResize(listener: () => void): void;
    onClose(listener: (event: CloseEventLike) => void): void;
    onClosed(listener: () => void): void;
    onTitleUpdated(listener: (title: string) => void): void;
    show(): void;
    hide(): void;
    focus(): void;
    restore(): void;
    flashFrame(flag: boolean): void;
    isMinimized(): boolean;
    isVisible(): boolean;
    isDestroyed(): boolean;
    maximize(): void;
    isMaximized(): boolean;
    getBounds(): WindowBounds;
    getNormalBounds(): WindowBounds;
    getContentBounds(): Rect;
    setBackgroundColor(color: string): void;
    setTitle(title: string): void;
    getTitle(): string;
    addChildView(view: ViewLike): void;
    removeChildView(view: ViewLike): void;
    destroy(): void;
}

export type CreatedWindow = {
    window: WindowLike;
    contents: unknown;
};

export type CreatedView = {
    view: ViewLike;
    contents: unknown;
};

export interface WindowFactory {
    createWindow(options: WindowCreateOptions): CreatedWindow;
    createView(options: ViewCreateOptions): CreatedView;
}

export type WindowRole = "local" | "remote";

export type CreateWindowOptions = {
    bounds: WindowBounds | null;
    maximized: boolean;
    workAreas: readonly Rect[];
    primaryWorkArea: Rect | null;
    backgroundColor: string;
    autoHideMenuBar: boolean;
    showOnReady?: boolean;
};

export type WindowManagerDeps = {
    factory: WindowFactory;
    preloadPath: string;
    consoleHostPreloadPath: string;
    platform: NodeJS.Platform;
    onContentsCreated?: (contents: unknown, role: WindowRole) => void;
};

export class WindowManager {
    private window: WindowLike | null = null;
    private remoteView: ViewLike | null = null;
    private remoteAttached = false;
    private shown = false;
    private localTitle = "";
    private remoteTitle: string | null = null;
    private remoteFailLoadHandler: ((errorCode: number, isMainFrame: boolean) => void) | null = null;
    private windowStateHandler: ((state: WindowState) => void) | null = null;
    private windowClosedHandler: (() => void) | null = null;
    private closeInterceptor: (() => boolean) | null = null;
    private autoShow = true;

    constructor(private readonly deps: WindowManagerDeps) {}

    setRemoteFailLoadHandler(handler: ((errorCode: number, isMainFrame: boolean) => void) | null): void {
        this.remoteFailLoadHandler = handler;
    }

    setWindowStateHandler(handler: ((state: WindowState) => void) | null): void {
        this.windowStateHandler = handler;
    }

    setWindowClosedHandler(handler: (() => void) | null): void {
        this.windowClosedHandler = handler;
    }

    setCloseInterceptor(handler: (() => boolean) | null): void {
        this.closeInterceptor = handler;
    }

    createWindow(options: CreateWindowOptions): void {
        const bounds = chooseInitialBounds(options.bounds, options.workAreas, options.primaryWorkArea);
        const localPreferences = buildWebPreferences("local", {
            desktop: this.deps.preloadPath,
            consoleHost: this.deps.consoleHostPreloadPath,
        });
        const created = this.deps.factory.createWindow({
            width: bounds.width,
            height: bounds.height,
            x: bounds.x,
            y: bounds.y,
            minWidth: WINDOW_MIN_WIDTH,
            minHeight: WINDOW_MIN_HEIGHT,
            show: false,
            backgroundColor: options.backgroundColor,
            autoHideMenuBar: options.autoHideMenuBar,
            webPreferences: localPreferences,
        });
        const window = created.window;
        this.window = window;
        this.remoteView = null;
        this.remoteAttached = false;
        this.shown = false;
        this.autoShow = options.showOnReady ?? true;
        this.remoteTitle = null;
        this.localTitle = window.getTitle();
        this.deps.onContentsCreated?.(created.contents, "local");
        window.onReadyToShow(() => this.showOnce());
        window.onResize(() => this.syncRemoteBounds());
        window.onTitleUpdated((title: string) => {
            this.localTitle = title;
            if (this.window !== window) {
                return;
            }
            if (this.remoteAttached) {
                if (this.remoteTitle !== null) {
                    window.setTitle(this.remoteTitle);
                }
                return;
            }
            window.setTitle(title);
        });
        window.onClose((event: CloseEventLike) => {
            if (window.isDestroyed()) {
                return;
            }
            if (this.windowStateHandler !== null) {
                const normalBounds = window.getNormalBounds();
                this.windowStateHandler({
                    bounds: normalBounds,
                    maximized: window.isMaximized(),
                });
            }
            if (this.closeInterceptor !== null && this.closeInterceptor()) {
                event.preventDefault();
                window.hide();
            }
        });
        window.onClosed(() => {
            if (this.window !== window) {
                return;
            }
            this.window = null;
            this.remoteAttached = false;
            this.shown = false;
            this.localTitle = "";
            this.remoteTitle = null;
            const remote = this.remoteView;
            this.remoteView = null;
            if (remote !== null) {
                try {
                    remote.close();
                } catch {
                    void 0;
                }
            }
            if (this.windowClosedHandler !== null) {
                this.windowClosedHandler();
            }
        });
        if (options.maximized) {
            window.maximize();
        }
    }

    hasWindow(): boolean {
        return this.window !== null && !this.window.isDestroyed();
    }

    loadLocal(page: AppPage): void {
        const window = this.window;
        if (window === null || window.isDestroyed()) {
            return;
        }
        this.closeRemoteView();
        window.setTitle(this.localTitle);
        void window.loadURL(appPageUrl(page)).catch(() => undefined);
    }

    loadRemote(url: string): void {
        const window = this.window;
        if (window === null || window.isDestroyed()) {
            return;
        }
        const view = this.ensureRemoteView();
        if (!this.remoteAttached) {
            window.addChildView(view);
            this.remoteAttached = true;
            this.syncRemoteBounds();
        }
        if (this.remoteTitle !== null) {
            window.setTitle(this.remoteTitle);
        }
        void view.loadURL(url).catch(() => undefined);
    }

    private closeRemoteView(): void {
        const view = this.remoteView;
        if (view === null) {
            return;
        }
        if (this.remoteAttached && this.window !== null && !this.window.isDestroyed()) {
            this.window.removeChildView(view);
        }
        this.remoteAttached = false;
        this.remoteView = null;
        this.remoteTitle = null;
        try {
            view.close();
        } catch {
            void 0;
        }
    }

    private ensureRemoteView(): ViewLike {
        if (this.remoteView !== null) {
            return this.remoteView;
        }
        const remotePreferences = buildWebPreferences("remote", {
            desktop: this.deps.preloadPath,
            consoleHost: this.deps.consoleHostPreloadPath,
        });
        const created = this.deps.factory.createView({ webPreferences: remotePreferences });
        const view = created.view;
        this.remoteView = view;
        this.deps.onContentsCreated?.(created.contents, "remote");
        view.onDidFinishLoad(() => {
            if (this.remoteView === view) {
                this.showOnce();
            }
        });
        view.onDidFailLoad((errorCode, _description, _url, isMainFrame) => {
            if (this.remoteView === view && this.remoteFailLoadHandler !== null) {
                this.remoteFailLoadHandler(errorCode, isMainFrame);
            }
        });
        view.onPageTitleUpdated((title: string) => {
            if (this.remoteView !== view) {
                return;
            }
            this.remoteTitle = title;
            if (this.remoteAttached && this.window !== null && !this.window.isDestroyed()) {
                this.window.setTitle(title);
            }
        });
        view.setBounds(this.contentBounds());
        return view;
    }

    private contentBounds(): Rect {
        if (this.window === null) {
            return { x: 0, y: 0, width: 0, height: 0 };
        }
        const bounds = this.window.getContentBounds();
        return { x: 0, y: 0, width: Math.max(0, bounds.width), height: Math.max(0, bounds.height) };
    }

    private syncRemoteBounds(): void {
        if (this.remoteView === null || this.window === null || this.window.isDestroyed()) {
            return;
        }
        this.remoteView.setBounds(this.contentBounds());
    }

    showOnce(): void {
        if (this.shown || !this.autoShow) {
            return;
        }
        const window = this.window;
        if (window === null || window.isDestroyed()) {
            return;
        }
        this.shown = true;
        window.show();
    }

    hide(): void {
        const window = this.window;
        if (window === null || window.isDestroyed()) {
            return;
        }
        this.shown = false;
        window.hide();
    }

    present(): void {
        const window = this.window;
        if (window === null || window.isDestroyed()) {
            return;
        }
        this.shown = true;
        if (window.isMinimized()) {
            window.restore();
        }
        window.show();
        window.focus();
    }

    flashFrame(flag: boolean = true): void {
        const window = this.window;
        if (window === null || window.isDestroyed()) {
            return;
        }
        window.flashFrame(flag);
    }

    setBackgroundColor(color: string): void {
        const window = this.window;
        if (window === null || window.isDestroyed()) {
            return;
        }
        window.setBackgroundColor(color);
    }

    isVisible(): boolean {
        const window = this.window;
        return window !== null && !window.isDestroyed() && window.isVisible();
    }

    isMinimized(): boolean {
        const window = this.window;
        return window !== null && !window.isDestroyed() && window.isMinimized();
    }

    isDestroyed(): boolean {
        return this.window === null || this.window.isDestroyed();
    }

    destroy(): void {
        const window = this.window;
        if (window !== null && !window.isDestroyed()) {
            window.destroy();
        }
    }
}
