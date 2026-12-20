import {
    app,
    dialog,
    ipcMain,
    Menu,
    nativeImage,
    nativeTheme,
    net,
    protocol,
    safeStorage,
    screen,
    session,
    shell,
    Tray,
    type NativeImage,
} from "electron";
import { join } from "node:path";
import { APP_ORIGIN, APP_SCHEME } from "./constants.js";
import { register as registerConsoleHostSession } from "./console-host-session.js";
import { createElectronNotificationFactory, createElectronWindowFactory } from "./electron-adapter.js";
import { GuardInstaller, installSessionGuards, type PermissionSession } from "./guard-wiring.js";
import type { GuardContext } from "./guards.js";
import { registerIpcHandlers } from "./ipc-handlers.js";
import { resolveLocale } from "./locale.js";
import { loadProfileLogo } from "./logo.js";
import { autoHideMenuBarFor, installMenu, type MenuTarget } from "./menu.js";
import {
    configureAppUserModelId,
    ConsoleNotifications,
    createFakeNotificationBackend,
    resolveFakeNotifierLogPath,
    resolveNotificationIcon,
} from "./notifications.js";
import { applyLoginItem, BackgroundMode, parseBackgroundArg } from "./local-server/background.js";
import { LocalServerController } from "./local-server/controller.js";
import { resolveServerPaths } from "./local-server/paths.js";
import type { SafeStorageAdapter } from "./local-server/secrets.js";
import { parsePopServerDataArg, parsePopUserDataArg, loadProductProfile } from "./product-loader.js";
import { createAppProtocolHandler } from "./protocol-app.js";
import { probeServer, type ProbeFetch } from "./probe.js";
import { SettingsStore } from "./settings-store.js";
import { ShellController } from "./shell-controller.js";
import { themeBackgroundColor } from "./theme.js";
import { resolveTrayIconPath, TrayManager } from "./tray.js";
import { buildUserAgent } from "./user-agent.js";
import { WindowManager } from "./window-manager.js";

const EMPTY_CONTEXT: GuardContext = {
    serverOrigin: null,
    loginOrigin: null,
    appOrigin: APP_ORIGIN,
};

const electronFetch: ProbeFetch = (url, init) =>
    net.fetch(url, {
        method: init.method,
        credentials: init.credentials,
        redirect: init.redirect,
        headers: init.headers,
        signal: init.signal,
    });

async function main(): Promise<void> {
    const argv = process.argv;
    const backgroundRequested = parseBackgroundArg(argv);
    const product = loadProductProfile({
        argv,
        isPackaged: app.isPackaged,
        resourcesPath: process.resourcesPath,
    });
    if (!product.ok) {
        dialog.showErrorBox("Desktop profile error", product.message);
        app.exit(1);
        return;
    }
    app.setName(product.profile.productName);
    configureAppUserModelId(process.platform, product.profile.appId, (appId) => app.setAppUserModelId(appId));
    const userDataOverride = parsePopUserDataArg(argv);
    if (userDataOverride !== null) {
        app.setPath("userData", userDataOverride);
    }
    if (!app.requestSingleInstanceLock()) {
        app.quit();
        return;
    }
    protocol.registerSchemesAsPrivileged([
        {
            scheme: APP_SCHEME,
            privileges: {
                standard: true,
                secure: true,
                supportFetchAPI: true,
                stream: true,
                corsEnabled: false,
            },
        },
    ]);

    let controller: ShellController | null = null;
    let windowManager: WindowManager | null = null;
    let store: SettingsStore | null = null;
    let localController: LocalServerController | null = null;
    let backgroundMode: BackgroundMode | null = null;
    let trayManager: TrayManager | null = null;
    let quitInProgress = false;

    const guardInstaller = new GuardInstaller({
        getContext: () => (controller === null ? EMPTY_CONTEXT : controller.guardContext()),
        openExternal: (url) => shell.openExternal(url),
        popupBackgroundColor: () => themeBackgroundColor(nativeTheme.shouldUseDarkColors),
    });
    app.on("web-contents-created", (_event, contents) => {
        const contentsUrl = contents.getURL();
        if (contentsUrl.startsWith("devtools://") || contentsUrl.startsWith("chrome-devtools://")) {
            return;
        }
        guardInstaller.install(contents);
    });

    const reopenWindow = (): void => {
        if (windowManager === null || controller === null || store === null) {
            return;
        }
        const current = store.get();
        const displays = screen.getAllDisplays().map((display) => display.workArea);
        const primary = screen.getPrimaryDisplay().workArea;
        windowManager.createWindow({
            bounds: current.window.bounds,
            maximized: current.window.maximized,
            workAreas: displays,
            primaryWorkArea: primary,
            backgroundColor: themeBackgroundColor(nativeTheme.shouldUseDarkColors),
            autoHideMenuBar: autoHideMenuBarFor(process.platform),
        });
        controller.resume();
    };

    app.on("second-instance", () => {
        if (backgroundMode !== null) {
            backgroundMode.handleSecondInstance();
            return;
        }
        if (windowManager !== null && windowManager.hasWindow()) {
            windowManager.present();
            return;
        }
        reopenWindow();
    });
    app.on("before-quit", (event) => {
        controller?.dispose();
        void session.defaultSession.cookies.flushStore().catch(() => undefined);
        if (!quitInProgress && localController !== null && localController.isActive()) {
            quitInProgress = true;
            event.preventDefault();
            void localController.stopForQuit().finally(() => {
                app.quit();
            });
        }
    });
    app.on("window-all-closed", () => {
        if (process.platform !== "darwin") {
            app.quit();
        }
    });

    await app.whenReady();

    store = new SettingsStore(join(app.getPath("userData"), "settings.json"));
    const initialSettings = store.load();
    const rendererRoot = join(app.getAppPath(), "out", "renderer");
    const preloadPath = join(app.getAppPath(), "out", "preload", "connect.js");
    const consoleHostPreloadPath = join(app.getAppPath(), "out", "preload", "console-host.js");
    const appProtocolHandler = createAppProtocolHandler(rendererRoot);
    protocol.handle(APP_SCHEME, (request) => appProtocolHandler(request));

    const locale = resolveLocale(app.getLocale());
    const serverPaths = resolveServerPaths({
        platform: process.platform,
        homeDir: app.getPath("home"),
        env: process.env,
        overrideDir: parsePopServerDataArg(argv),
    });
    const safeStorageAdapter: SafeStorageAdapter = {
        isEncryptionAvailable: () => safeStorage.isEncryptionAvailable(),
        getSelectedStorageBackend: () => {
            try {
                return safeStorage.getSelectedStorageBackend();
            } catch {
                return "unknown";
            }
        },
        encryptString: (plainText) => safeStorage.encryptString(plainText),
        decryptString: (encrypted) => safeStorage.decryptString(encrypted),
    };
    const syncLoginItem = (enabled: boolean): void => {
        applyLoginItem({
            platform: process.platform,
            enabled,
            setLoginItemSettings: (settings) => app.setLoginItemSettings(settings),
            homeDir: app.getPath("home"),
            env: process.env,
            executablePath: process.execPath,
            executableName: product.profile.executableName,
            productName: product.profile.productName,
        });
    };
    const local = new LocalServerController({
        paths: serverPaths,
        store,
        platform: process.platform,
        parentEnv: process.env,
        safeStorage: safeStorageAdapter,
        isPackaged: app.isPackaged,
        resourcesPath: process.resourcesPath,
        openPath: (folder) => shell.openPath(folder),
        defaultLocale: locale,
        onStartAtLoginChange: syncLoginItem,
    });
    localController = local;
    const logoDataUrl = loadProfileLogo(product.profileDir);
    session.defaultSession.setUserAgent(
        buildUserAgent(session.defaultSession.getUserAgent(), app.getVersion(), product.profile.id),
    );
    installSessionGuards(session.defaultSession as unknown as PermissionSession, {
        getContext: () => (controller === null ? EMPTY_CONTEXT : controller.guardContext()),
    });

    const factory = createElectronWindowFactory();
    const manager = new WindowManager({
        factory,
        preloadPath,
        consoleHostPreloadPath,
        platform: process.platform,
        onContentsCreated: (contents, role) => {
            guardInstaller.install(contents as object);
            if (role === "local") {
                guardInstaller.markLocal(contents as object);
            }
        },
    });
    windowManager = manager;
    manager.setWindowStateHandler((state) => {
        try {
            store?.setWindowState(state);
        } catch {
            void 0;
        }
    });
    const startLocalAndSync = async () => {
        const state = await local.start();
        backgroundMode?.syncTray();
        return state;
    };
    const stopLocalAndSync = async () => {
        const state = await local.stop();
        backgroundMode?.syncTray();
        return state;
    };
    const shellController = new ShellController({
        profile: product.profile,
        logoDataUrl,
        locale,
        store,
        surface: manager,
        probe: (origin) => probeServer(origin, { fetch: electronFetch }),
        local: {
            configured: () => local.configured(),
            isActive: () => local.isActive(),
            localOrigin: () => local.localOrigin(),
            start: startLocalAndSync,
            stop: stopLocalAndSync,
        },
        appOrigin: APP_ORIGIN,
    });
    controller = shellController;
    const trayIconPath = resolveTrayIconPath(product.profileDir);
    const trayImage = trayIconPath === null ? null : nativeImage.createFromPath(trayIconPath);
    trayManager = new TrayManager({
        factory: {
            create: (icon) => new Tray(icon as NativeImage),
        },
        menuTarget: Menu as unknown as MenuTarget,
        icon: trayImage !== null && !trayImage.isEmpty() ? trayImage : null,
        tooltip: product.profile.productName,
        actions: {
            onOpen: () => backgroundMode?.presentOrReopen(),
            onOpenLocalServer: () => {
                backgroundMode?.presentOrReopen();
                controller?.openLocalFromMenu();
            },
            onQuit: () => app.quit(),
        },
    });
    backgroundMode = new BackgroundMode({
        getServerKind: () => store?.get().serverKind ?? null,
        isKeepRunning: () => store?.get().local.keepRunning ?? false,
        isServerActive: () => local.isActive(),
        hideWindow: () => manager.hide(),
        presentWindow: () => manager.present(),
        reopenWindow,
        hasWindow: () => manager.hasWindow(),
        syncTray: (visible) => trayManager?.sync(visible),
    });
    manager.setCloseInterceptor(() => backgroundMode?.closeInterceptor() ?? false);
    manager.setRemoteFailLoadHandler((errorCode, isMainFrame) => {
        shellController.handleRemoteFailLoad(errorCode, isMainFrame);
    });
    manager.setWindowClosedHandler(() => {
        shellController.handleWindowClosed();
    });
    installMenu(Menu as unknown as MenuTarget, {
        serverMode: product.profile.server.mode,
        serverLocal: product.profile.server.mode === "prompt" && product.profile.server.local === true,
        platform: process.platform,
        onChangeServer: () => shellController.openChangeServerFromMenu(),
        onOpenLocalServer: () => shellController.openLocalFromMenu(),
    });
    registerIpcHandlers(ipcMain, {
        getServerState: () => shellController.getServerState(),
        testServer: (input) => shellController.testServer(input),
        saveServer: (origin) => shellController.saveServer(origin),
        cancel: (action) => shellController.cancel(action),
        retry: () => shellController.retry(),
        localeValue: () => shellController.localeValue(),
        getLocalState: () => local.getState(),
        checkLocal: () => local.check(),
        runLocalStep: (step) => local.runStep(step),
        cancelLocal: () => local.cancel(),
        getLocalSettings: () => local.getSettings(),
        setLocalSettings: (update) => local.setSettings(update),
        startLocal: startLocalAndSync,
        stopLocal: stopLocalAndSync,
        restartLocal: async () => {
            const state = await local.restart();
            backgroundMode?.syncTray();
            return state;
        },
        revealLocalToken: () => local.revealToken(),
        openLocalFolder: (kind) => local.openFolder(kind),
        choose: (choice) => shellController.choose(choice),
        testLocalLlm: (input) => local.testLlm(input),
        backToChoice: () => shellController.backToChoice(),
    });
    registerConsoleHostSession(ipcMain, () => local.managedSession());
    const fakeNotifierPath = resolveFakeNotifierLogPath({
        env: process.env,
        isPackaged: app.isPackaged,
        argv,
    });
    const fakeNotifier = fakeNotifierPath === null ? null : createFakeNotificationBackend(fakeNotifierPath);
    if (fakeNotifier !== null) {
        (globalThis as unknown as Record<string, unknown>)["__pophSmokeNotifier"] = {
            click: (tag: string) => fakeNotifier.click(tag),
        };
    }
    const notifications = new ConsoleNotifications({
        backend: fakeNotifier ?? createElectronNotificationFactory(),
        getServerOrigin: () => (controller === null ? null : controller.guardContext().serverOrigin),
        presentWindow: () => manager.present(),
        focusApp: () => app.focus({ steal: true }),
        flashWindow: () => manager.flashFrame(true),
        platform: process.platform,
        iconPath: resolveNotificationIcon(product.profileDir),
    });
    notifications.register(ipcMain);

    nativeTheme.on("updated", () => {
        manager.setBackgroundColor(themeBackgroundColor(nativeTheme.shouldUseDarkColors));
    });
    app.on("activate", () => {
        if (backgroundMode !== null) {
            backgroundMode.handleActivate();
            return;
        }
        if (manager.hasWindow()) {
            manager.present();
            return;
        }
        reopenWindow();
    });

    syncLoginItem(initialSettings.local.startAtLogin);
    manager.createWindow({
        bounds: initialSettings.window.bounds,
        maximized: initialSettings.window.maximized,
        workAreas: screen.getAllDisplays().map((display) => display.workArea),
        primaryWorkArea: screen.getPrimaryDisplay().workArea,
        backgroundColor: themeBackgroundColor(nativeTheme.shouldUseDarkColors),
        autoHideMenuBar: autoHideMenuBarFor(process.platform),
        showOnReady: !backgroundRequested,
    });
    await shellController.start();
    backgroundMode?.syncTray();
}

void main().catch((error: unknown) => {
    const message = error instanceof Error ? error.message : String(error);
    dialog.showErrorBox("Desktop startup error", message);
    app.exit(1);
});
