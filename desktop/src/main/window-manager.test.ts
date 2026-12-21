import { describe, expect, it } from "vitest";
import type { Rect, WindowBounds } from "./geometry.js";
import type { HardenedWebPreferences } from "./prefs.js";
import type { WindowState } from "./settings-store.js";
import {
    WindowManager,
    type CreatedView,
    type CreatedWindow,
    type ViewCreateOptions,
    type ViewLike,
    type WindowCreateOptions,
    type WindowFactory,
    type WindowLike,
} from "./window-manager.js";

class FakeView implements ViewLike {
    readonly boundsCalls: Rect[] = [];
    readonly loadedUrls: string[] = [];
    closed = false;
    private finishListener: (() => void) | null = null;
    private failListener: ((errorCode: number, description: string, url: string, isMainFrame: boolean) => void) | null = null;
    private titleListener: ((title: string, explicitSet: boolean) => void) | null = null;

    close(): void {
        this.closed = true;
    }

    onPageTitleUpdated(listener: (title: string, explicitSet: boolean) => void): void {
        this.titleListener = listener;
    }

    emitTitle(title: string): void {
        this.titleListener?.(title, true);
    }

    setBounds(bounds: Rect): void {
        this.boundsCalls.push(bounds);
    }

    loadURL(url: string): Promise<void> {
        this.loadedUrls.push(url);
        return Promise.resolve();
    }

    onDidFinishLoad(listener: () => void): void {
        this.finishListener = listener;
    }

    onDidFailLoad(listener: (errorCode: number, description: string, url: string, isMainFrame: boolean) => void): void {
        this.failListener = listener;
    }

    emitFinish(): void {
        this.finishListener?.();
    }

    emitFail(errorCode: number, isMainFrame: boolean): void {
        this.failListener?.(errorCode, "failed", "http://127.0.0.1:1/", isMainFrame);
    }
}

class FakeWindow implements WindowLike {
    readonly loadedUrls: string[] = [];
    readonly childViews: ViewLike[] = [];
    showCount = 0;
    hideCount = 0;
    focusCount = 0;
    restoreCount = 0;
    maximizeCount = 0;
    flashFrameCalls: boolean[] = [];
    maximized = false;
    minimized = false;
    visible = false;
    destroyed = false;
    backgroundColor: string;
    title = "Local Window";
    readonly bounds: WindowBounds;
    contentBounds: Rect = { x: 0, y: 0, width: 1200, height: 800 };
    private readyListener: (() => void) | null = null;
    private resizeListener: (() => void) | null = null;
    private closeListener: ((event: { preventDefault(): void }) => void) | null = null;
    closePrevented = false;
    private closedListener: (() => void) | null = null;
    private titleListener: ((title: string) => void) | null = null;

    constructor(options: WindowCreateOptions) {
        this.backgroundColor = options.backgroundColor;
        this.bounds = { x: options.x, y: options.y, width: options.width, height: options.height };
    }

    onTitleUpdated(listener: (title: string) => void): void {
        this.titleListener = listener;
    }

    setTitle(title: string): void {
        this.title = title;
    }

    getTitle(): string {
        return this.title;
    }

    emitTitleUpdate(title: string): void {
        this.title = title;
        this.titleListener?.(title);
    }

    loadURL(url: string): Promise<void> {
        this.loadedUrls.push(url);
        return Promise.resolve();
    }

    onReadyToShow(listener: () => void): void {
        this.readyListener = listener;
    }

    onResize(listener: () => void): void {
        this.resizeListener = listener;
    }

    onClose(listener: (event: { preventDefault(): void }) => void): void {
        this.closeListener = listener;
    }

    onClosed(listener: () => void): void {
        this.closedListener = listener;
    }

    show(): void {
        this.showCount += 1;
        this.visible = true;
    }

    hide(): void {
        this.hideCount += 1;
        this.visible = false;
    }

    focus(): void {
        this.focusCount += 1;
    }

    restore(): void {
        this.restoreCount += 1;
        this.minimized = false;
    }

    flashFrame(flag: boolean): void {
        this.flashFrameCalls.push(flag);
    }

    isMinimized(): boolean {
        return this.minimized;
    }

    isVisible(): boolean {
        return this.visible;
    }

    isDestroyed(): boolean {
        return this.destroyed;
    }

    maximize(): void {
        this.maximizeCount += 1;
        this.maximized = true;
    }

    isMaximized(): boolean {
        return this.maximized;
    }

    getBounds(): WindowBounds {
        return this.bounds;
    }

    getNormalBounds(): WindowBounds {
        return this.bounds;
    }

    getContentBounds(): Rect {
        return this.contentBounds;
    }

    setBackgroundColor(color: string): void {
        this.backgroundColor = color;
    }

    addChildView(view: ViewLike): void {
        this.childViews.push(view);
    }

    removeChildView(view: ViewLike): void {
        const index = this.childViews.indexOf(view);
        if (index !== -1) {
            this.childViews.splice(index, 1);
        }
    }

    destroy(): void {
        this.destroyed = true;
        this.visible = false;
        this.closedListener?.();
    }

    emitReady(): void {
        this.readyListener?.();
    }

    emitResize(bounds: Rect): void {
        this.contentBounds = bounds;
        this.resizeListener?.();
    }

    emitClose(): void {
        this.closePrevented = false;
        this.closeListener?.({
            preventDefault: () => {
                this.closePrevented = true;
            },
        });
    }
}

type RecordingFactory = WindowFactory & {
    windowOptions: WindowCreateOptions[];
    viewOptions: ViewCreateOptions[];
    windows: FakeWindow[];
    views: FakeView[];
    localContents: unknown[];
    remoteContents: unknown[];
};

function makeFactory(): RecordingFactory {
    const windowOptions: WindowCreateOptions[] = [];
    const viewOptions: ViewCreateOptions[] = [];
    const windows: FakeWindow[] = [];
    const views: FakeView[] = [];
    const localContents: unknown[] = [];
    const remoteContents: unknown[] = [];
    return {
        windowOptions,
        viewOptions,
        windows,
        views,
        localContents,
        remoteContents,
        createWindow(options: WindowCreateOptions): CreatedWindow {
            windowOptions.push(options);
            const window = new FakeWindow(options);
            windows.push(window);
            const contents = { id: `local-${windows.length}` };
            localContents.push(contents);
            return { window, contents };
        },
        createView(options: ViewCreateOptions): CreatedView {
            viewOptions.push(options);
            const view = new FakeView();
            views.push(view);
            const contents = { id: `remote-${views.length}` };
            remoteContents.push(contents);
            return { view, contents };
        },
    };
}

const workArea: Rect = { x: 0, y: 0, width: 1920, height: 1080 };

function setup() {
    const factory = makeFactory();
    const created: Array<{ contents: unknown; role: string }> = [];
    const manager = new WindowManager({
        factory,
        preloadPath: "/app/out/preload/connect.js",
        consoleHostPreloadPath: "/app/out/preload/console-host.js",
        platform: "linux",
        onContentsCreated: (contents, role) => created.push({ contents, role }),
    });
    return { factory, created, manager };
}

describe("WindowManager prefs per load", () => {
    it("creates the local window with the preload and loads local pages there", () => {
        const { factory, created, manager } = setup();
        manager.createWindow({
            bounds: { x: 100, y: 100, width: 1200, height: 800 },
            maximized: false,
            workAreas: [workArea],
            primaryWorkArea: workArea,
            backgroundColor: "#151719",
            autoHideMenuBar: true,
        });
        expect(factory.windowOptions).toHaveLength(1);
        const options = factory.windowOptions[0]!;
        expect(options.show).toBe(false);
        expect(options.minWidth).toBe(960);
        expect(options.minHeight).toBe(640);
        expect(options.width).toBe(1200);
        expect(options.height).toBe(800);
        expect(options.x).toBe(100);
        expect(options.y).toBe(100);
        expect(options.backgroundColor).toBe("#151719");
        expect(options.autoHideMenuBar).toBe(true);
        expect(options.webPreferences.contextIsolation).toBe(true);
        expect(options.webPreferences.nodeIntegration).toBe(false);
        expect(options.webPreferences.sandbox).toBe(true);
        expect(options.webPreferences.webviewTag).toBe(false);
        expect(options.webPreferences.navigateOnDragDrop).toBe(false);
        expect(options.webPreferences.preload).toBe("/app/out/preload/connect.js");
        expect(factory.viewOptions).toHaveLength(0);
        expect(created).toEqual([{ contents: factory.localContents[0], role: "local" }]);

        manager.loadLocal("connect");
        const window = factory.windows[0]!;
        expect(window.loadedUrls).toEqual(["app://local/connect.html"]);
        expect(factory.viewOptions).toHaveLength(0);

        manager.loadLocal("offline");
        expect(window.loadedUrls).toEqual(["app://local/connect.html", "app://local/offline.html"]);
    });

    it("loads the remote Console in a separate view with the console-host preload", () => {
        const { factory, created, manager } = setup();
        manager.createWindow({
            bounds: null,
            maximized: false,
            workAreas: [workArea],
            primaryWorkArea: workArea,
            backgroundColor: "#ffffff",
            autoHideMenuBar: true,
        });
        manager.loadRemote("http://127.0.0.1:43123");
        expect(factory.viewOptions).toHaveLength(1);
        const remotePrefs: HardenedWebPreferences = factory.viewOptions[0]!.webPreferences;
        expect(remotePrefs.contextIsolation).toBe(true);
        expect(remotePrefs.nodeIntegration).toBe(false);
        expect(remotePrefs.sandbox).toBe(true);
        expect(remotePrefs.webviewTag).toBe(false);
        expect(remotePrefs.navigateOnDragDrop).toBe(false);
        expect(remotePrefs.preload).toBe("/app/out/preload/console-host.js");
        expect(created).toEqual([
            { contents: factory.localContents[0], role: "local" },
            { contents: factory.remoteContents[0], role: "remote" },
        ]);
        const window = factory.windows[0]!;
        expect(window.loadedUrls).toEqual([]);
        expect(window.childViews).toEqual([factory.views[0]]);
        expect(factory.views[0]!.loadedUrls).toEqual(["http://127.0.0.1:43123"]);
        expect(factory.views[0]!.boundsCalls.at(-1)).toEqual({ x: 0, y: 0, width: 1200, height: 800 });
    });

    it("detaches and closes the remote view when returning to local content", () => {
        const { factory, manager } = setup();
        manager.createWindow({
            bounds: null,
            maximized: false,
            workAreas: [workArea],
            primaryWorkArea: workArea,
            backgroundColor: "#151719",
            autoHideMenuBar: true,
        });
        manager.loadRemote("http://127.0.0.1:43123");
        const window = factory.windows[0]!;
        const view = factory.views[0]!;
        expect(window.childViews).toEqual([view]);
        manager.loadLocal("connect");
        expect(window.childViews).toEqual([]);
        expect(view.closed).toBe(true);
        expect(window.loadedUrls).toEqual(["app://local/connect.html"]);
        manager.loadRemote("http://127.0.0.1:43123/agents");
        expect(factory.viewOptions).toHaveLength(2);
        const second = factory.views[1]!;
        expect(window.childViews).toEqual([second]);
        expect(second.loadedUrls).toEqual(["http://127.0.0.1:43123/agents"]);
        expect(factory.viewOptions[1]!.webPreferences.preload).toBe("/app/out/preload/console-host.js");
    });

    it("mirrors remote page titles to the native window and restores the local title", () => {
        const { factory, manager } = setup();
        manager.createWindow({
            bounds: null,
            maximized: false,
            workAreas: [workArea],
            primaryWorkArea: workArea,
            backgroundColor: "#151719",
            autoHideMenuBar: true,
        });
        const window = factory.windows[0]!;
        expect(window.title).toBe("Local Window");
        window.emitTitleUpdate("Connect · Local");
        expect(window.title).toBe("Connect · Local");
        manager.loadRemote("http://127.0.0.1:43123");
        const view = factory.views[0]!;
        view.emitTitle("Agents · Console");
        expect(window.title).toBe("Agents · Console");
        view.emitTitle("Agents (3) · Console");
        expect(window.title).toBe("Agents (3) · Console");
        window.emitTitleUpdate("Stale local title");
        expect(window.title).toBe("Agents (3) · Console");
        manager.loadLocal("offline");
        expect(window.title).toBe("Stale local title");
        view.emitTitle("Ignored after close");
        expect(window.title).toBe("Stale local title");
        manager.loadRemote("http://127.0.0.1:43123");
        const second = factory.views[1]!;
        expect(window.title).toBe("Stale local title");
        second.emitTitle("Inbox (5) · Console");
        expect(window.title).toBe("Inbox (5) · Console");
    });

    it("updates remote view bounds on resize", () => {
        const { factory, manager } = setup();
        manager.createWindow({
            bounds: null,
            maximized: false,
            workAreas: [workArea],
            primaryWorkArea: workArea,
            backgroundColor: "#151719",
            autoHideMenuBar: true,
        });
        manager.loadRemote("http://127.0.0.1:43123");
        factory.windows[0]!.emitResize({ x: 0, y: 0, width: 1500, height: 950 });
        expect(factory.views[0]!.boundsCalls.at(-1)).toEqual({ x: 0, y: 0, width: 1500, height: 950 });
    });
});

describe("WindowManager lifecycle", () => {
    it("shows the window once on ready-to-show and once on remote finish", () => {
        const { factory, manager } = setup();
        manager.createWindow({
            bounds: null,
            maximized: false,
            workAreas: [workArea],
            primaryWorkArea: workArea,
            backgroundColor: "#151719",
            autoHideMenuBar: true,
        });
        const window = factory.windows[0]!;
        expect(window.showCount).toBe(0);
        window.emitReady();
        window.emitReady();
        expect(window.showCount).toBe(1);
        manager.loadRemote("http://127.0.0.1:43123");
        factory.views[0]!.emitFinish();
        expect(window.showCount).toBe(1);
        manager.destroy();
    });

    it("shows the window when a remote view finishes before ready-to-show", () => {
        const { factory, manager } = setup();
        manager.createWindow({
            bounds: null,
            maximized: false,
            workAreas: [workArea],
            primaryWorkArea: workArea,
            backgroundColor: "#151719",
            autoHideMenuBar: true,
        });
        manager.loadRemote("http://127.0.0.1:43123");
        factory.views[0]!.emitFinish();
        expect(factory.windows[0]!.showCount).toBe(1);
        factory.windows[0]!.emitReady();
        expect(factory.windows[0]!.showCount).toBe(1);
    });

    it("forwards remote did-fail-load with code and frame flag", () => {
        const { factory, manager } = setup();
        const seen: Array<{ code: number; isMainFrame: boolean }> = [];
        manager.setRemoteFailLoadHandler((code, isMainFrame) => seen.push({ code, isMainFrame }));
        manager.createWindow({
            bounds: null,
            maximized: false,
            workAreas: [workArea],
            primaryWorkArea: workArea,
            backgroundColor: "#151719",
            autoHideMenuBar: true,
        });
        manager.loadRemote("http://127.0.0.1:43123");
        factory.views[0]!.emitFail(-105, true);
        factory.views[0]!.emitFail(-3, true);
        factory.views[0]!.emitFail(-105, false);
        expect(seen).toEqual([
            { code: -105, isMainFrame: true },
            { code: -3, isMainFrame: true },
            { code: -105, isMainFrame: false },
        ]);
    });

    it("reports window state on close and restores maximized windows", () => {
        const { factory, manager } = setup();
        const states: WindowState[] = [];
        manager.setWindowStateHandler((state) => states.push(state));
        manager.createWindow({
            bounds: null,
            maximized: true,
            workAreas: [workArea],
            primaryWorkArea: workArea,
            backgroundColor: "#151719",
            autoHideMenuBar: true,
        });
        const window = factory.windows[0]!;
        expect(window.maximizeCount).toBe(1);
        window.emitClose();
        expect(states).toEqual([
            {
                bounds: { x: 240, y: 90, width: 1440, height: 900 },
                maximized: true,
            },
        ]);
    });

    it("falls back to default bounds when saved bounds are off-screen", () => {
        const { factory, manager } = setup();
        manager.createWindow({
            bounds: { x: -5000, y: -5000, width: 1200, height: 800 },
            maximized: false,
            workAreas: [workArea],
            primaryWorkArea: workArea,
            backgroundColor: "#151719",
            autoHideMenuBar: true,
        });
        const options = factory.windowOptions[0]!;
        expect(options.width).toBe(1440);
        expect(options.height).toBe(900);
    });

    it("closes the remote view and notifies when the window closes", () => {
        const { factory, manager } = setup();
        let closed = 0;
        manager.setWindowClosedHandler(() => {
            closed += 1;
        });
        manager.createWindow({
            bounds: null,
            maximized: false,
            workAreas: [workArea],
            primaryWorkArea: workArea,
            backgroundColor: "#151719",
            autoHideMenuBar: true,
        });
        manager.loadRemote("http://127.0.0.1:43123");
        const view = factory.views[0]!;
        manager.destroy();
        expect(view.closed).toBe(true);
        expect(closed).toBe(1);
        expect(manager.hasWindow()).toBe(false);
        expect(manager.isDestroyed()).toBe(true);
    });

    it("presents a minimized window and updates background color", () => {
        const { factory, manager } = setup();
        manager.createWindow({
            bounds: null,
            maximized: false,
            workAreas: [workArea],
            primaryWorkArea: workArea,
            backgroundColor: "#151719",
            autoHideMenuBar: true,
        });
        const window = factory.windows[0]!;
        window.minimized = true;
        manager.present();
        expect(window.restoreCount).toBe(1);
        expect(window.focusCount).toBe(1);
        expect(window.isVisible()).toBe(true);
        expect(manager.isVisible()).toBe(true);
        expect(manager.isMinimized()).toBe(false);
        manager.setBackgroundColor("#ffffff");
        expect(window.backgroundColor).toBe("#ffffff");
        expect(manager.hasWindow()).toBe(true);
        manager.flashFrame(true);
        manager.flashFrame(false);
        expect(window.flashFrameCalls).toEqual([true, false]);
        manager.destroy();
        expect(manager.hasWindow()).toBe(false);
        expect(manager.isDestroyed()).toBe(true);
    });

    it("hides instead of closing when the close interceptor accepts", () => {
        const { factory, manager } = setup();
        const states: WindowState[] = [];
        manager.setWindowStateHandler((state) => states.push(state));
        manager.setCloseInterceptor(() => true);
        manager.createWindow({
            bounds: null,
            maximized: false,
            workAreas: [workArea],
            primaryWorkArea: workArea,
            backgroundColor: "#151719",
            autoHideMenuBar: true,
        });
        const window = factory.windows[0]!;
        window.visible = true;
        window.emitClose();
        expect(window.closePrevented).toBe(true);
        expect(window.hideCount).toBe(1);
        expect(window.isVisible()).toBe(false);
        expect(manager.hasWindow()).toBe(true);
        expect(states).toHaveLength(1);
        manager.present();
        expect(window.isVisible()).toBe(true);
        expect(manager.isVisible()).toBe(true);
    });

    it("does not prevent close when the interceptor refuses or is cleared", () => {
        const { factory, manager } = setup();
        manager.setCloseInterceptor(() => false);
        manager.createWindow({
            bounds: null,
            maximized: false,
            workAreas: [workArea],
            primaryWorkArea: workArea,
            backgroundColor: "#151719",
            autoHideMenuBar: true,
        });
        const window = factory.windows[0]!;
        window.emitClose();
        expect(window.closePrevented).toBe(false);
        expect(window.hideCount).toBe(0);
        manager.setCloseInterceptor(null);
        window.emitClose();
        expect(window.closePrevented).toBe(false);
        expect(window.hideCount).toBe(0);
    });

    it("hides the window through hide without destroying it", () => {
        const { factory, manager } = setup();
        manager.createWindow({
            bounds: null,
            maximized: false,
            workAreas: [workArea],
            primaryWorkArea: workArea,
            backgroundColor: "#151719",
            autoHideMenuBar: true,
        });
        const window = factory.windows[0]!;
        window.visible = true;
        manager.hide();
        expect(window.hideCount).toBe(1);
        expect(manager.hasWindow()).toBe(true);
        expect(manager.isVisible()).toBe(false);
        manager.present();
        expect(manager.isVisible()).toBe(true);
    });

    it("does not auto-show when created with showOnReady false until presented", () => {
        const { factory, manager } = setup();
        manager.createWindow({
            bounds: null,
            maximized: false,
            workAreas: [workArea],
            primaryWorkArea: workArea,
            backgroundColor: "#151719",
            autoHideMenuBar: true,
            showOnReady: false,
        });
        const window = factory.windows[0]!;
        window.emitReady();
        expect(window.showCount).toBe(0);
        manager.loadRemote("http://127.0.0.1:43123");
        factory.views[0]!.emitFinish();
        expect(window.showCount).toBe(0);
        manager.present();
        expect(window.showCount).toBe(1);
        expect(window.isVisible()).toBe(true);
    });
});
