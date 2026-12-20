import { BrowserWindow, Notification, WebContentsView } from "electron";
import type { Rect } from "./geometry.js";
import type { NativeNotification, NativeNotificationOptions, NotificationBackend } from "./notifications.js";
import type {
    CloseEventLike,
    CreatedView,
    CreatedWindow,
    ViewCreateOptions,
    ViewLike,
    WindowCreateOptions,
    WindowFactory,
    WindowLike,
} from "./window-manager.js";

export function createElectronWindowFactory(): WindowFactory {
    const rawViews = new WeakMap<ViewLike, WebContentsView>();
    return {
        createWindow(options: WindowCreateOptions): CreatedWindow {
            const win = new BrowserWindow({
                width: options.width,
                height: options.height,
                x: options.x,
                y: options.y,
                minWidth: options.minWidth,
                minHeight: options.minHeight,
                show: options.show,
                backgroundColor: options.backgroundColor,
                autoHideMenuBar: options.autoHideMenuBar,
                webPreferences: options.webPreferences,
            });
            const window: WindowLike = {
                loadURL: (url: string) => win.loadURL(url),
                onReadyToShow: (listener: () => void) => {
                    win.once("ready-to-show", listener);
                },
                onResize: (listener: () => void) => {
                    win.on("resize", listener);
                },
                onClose: (listener: (event: CloseEventLike) => void) => {
                    win.on("close", listener);
                },
                onClosed: (listener: () => void) => {
                    win.on("closed", listener);
                },
                onTitleUpdated: (listener: (title: string) => void) => {
                    win.webContents.on("page-title-updated", (_event, title) => {
                        listener(title);
                    });
                },
                show: () => win.show(),
                hide: () => win.hide(),
                focus: () => win.focus(),
                restore: () => {
                    if (win.isMinimized()) {
                        win.restore();
                    }
                },
                flashFrame: (flag: boolean) => win.flashFrame(flag),
                isMinimized: () => win.isMinimized(),
                isVisible: () => win.isVisible(),
                isDestroyed: () => win.isDestroyed(),
                maximize: () => win.maximize(),
                isMaximized: () => win.isMaximized(),
                getBounds: () => win.getBounds(),
                getNormalBounds: () => win.getNormalBounds(),
                getContentBounds: () => win.getContentBounds(),
                setBackgroundColor: (color: string) => win.setBackgroundColor(color),
                setTitle: (title: string) => win.setTitle(title),
                getTitle: () => win.getTitle(),
                addChildView: (view: ViewLike) => {
                    const raw = rawViews.get(view);
                    if (raw !== undefined) {
                        win.contentView.addChildView(raw);
                    }
                },
                removeChildView: (view: ViewLike) => {
                    const raw = rawViews.get(view);
                    if (raw !== undefined) {
                        win.contentView.removeChildView(raw);
                    }
                },
                destroy: () => win.destroy(),
            };
            return { window, contents: win.webContents };
        },
        createView(options: ViewCreateOptions): CreatedView {
            const rawView = new WebContentsView({ webPreferences: options.webPreferences });
            const view: ViewLike = {
                setBounds: (bounds: Rect) => rawView.setBounds(bounds),
                loadURL: (url: string) => rawView.webContents.loadURL(url),
                close: () => rawView.webContents.close(),
                onDidFinishLoad: (listener: () => void) => {
                    rawView.webContents.on("did-finish-load", listener);
                },
                onDidFailLoad: (
                    listener: (errorCode: number, errorDescription: string, url: string, isMainFrame: boolean) => void,
                ) => {
                    rawView.webContents.on(
                        "did-fail-load",
                        (_event, errorCode, errorDescription, validatedUrl, isMainFrame) => {
                            listener(errorCode, errorDescription, validatedUrl, isMainFrame);
                        },
                    );
                },
                onPageTitleUpdated: (listener: (title: string, explicitSet: boolean) => void) => {
                    rawView.webContents.on("page-title-updated", (_event, title, explicitSet) => {
                        listener(title, explicitSet);
                    });
                },
            };
            rawViews.set(view, rawView);
            return { view, contents: rawView.webContents };
        },
    };
}

export function createElectronNotificationFactory(): NotificationBackend {
    return {
        isSupported: () => Notification.isSupported(),
        create(options: NativeNotificationOptions): NativeNotification {
            const notification = new Notification({
                title: options.title,
                body: options.body,
                silent: options.silent,
                ...(options.icon === undefined ? {} : { icon: options.icon }),
            });
            return {
                onClick: (listener: () => void) => {
                    notification.on("click", listener);
                },
                onClose: (listener: () => void) => {
                    notification.on("close", listener);
                },
                onFailed: (listener: () => void) => {
                    notification.on("failed", listener);
                },
                show: () => notification.show(),
                close: () => {
                    try {
                        notification.close();
                    } catch {
                        void 0;
                    }
                },
            };
        },
    };
}
