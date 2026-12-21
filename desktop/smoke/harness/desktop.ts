import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { _electron as electron, expect, type ElectronApplication, type Locator, type Page, type TestInfo } from "@playwright/test";
import { notifierLogPath } from "../fake-notifier.mjs";
import { closeTrackedApp, trackApp } from "./test";

export { closeTrackedApp };

export type ServerProfile = "prompt" | "fixed" | "local";

export type LaunchOptions = {
    serverDataDir?: string;
};

export type PophState = {
    schema: number;
    baseUrl: string;
    port: number;
    token: string;
    pid: number | null;
    statePath: string;
};

export function requireEnv(name: string): string {
    const value = process.env[name];
    if (typeof value !== "string" || value === "") {
        throw new Error(`smoke environment variable is missing: ${name}`);
    }
    return value;
}

export const DESKTOP_DIR = (): string => requireEnv("POPH_SMOKE_DESKTOP");
export const outDir = (): string => requireEnv("POPH_SMOKE_OUT");
export const serverOrigin = (): string => requireEnv("POPH_SMOKE_SERVER_URL");
export const serverHost = (): string => new URL(serverOrigin()).host;
export const tempRoot = (): string => requireEnv("POPH_SMOKE_TEMP_ROOT");
export const openLogPath = (): string => requireEnv("POPH_SMOKE_OPEN_LOG");
export const pophStatePath = (): string => requireEnv("POPH_SMOKE_STATE");

export function smokeNotifierLogPath(): string {
    return notifierLogPath(tempRoot());
}

export function delay(ms: number): Promise<void> {
    return new Promise((resolvePromise) => {
        setTimeout(resolvePromise, ms);
    });
}

export function userDataDir(name: string): string {
    const dir = join(requireEnv("POPH_SMOKE_USERDATA_ROOT"), name);
    mkdirSync(dir, { recursive: true });
    return dir;
}

export function readPophState(): PophState {
    return JSON.parse(readFileSync(pophStatePath(), "utf8")) as PophState;
}

export function runPophControl(command: "stop" | "restart"): void {
    const script = join(DESKTOP_DIR(), "smoke", "harness", "poph.mjs");
    try {
        execFileSync(process.execPath, [script, command, "--state", pophStatePath()], {
            encoding: "utf8",
            timeout: 60_000,
            stdio: ["ignore", "pipe", "pipe"],
        });
    } catch (error) {
        const stderr =
            error !== null && typeof error === "object" && "stderr" in error
                ? String((error as { stderr?: unknown }).stderr ?? "")
                : "";
        const message = error instanceof Error ? error.message : String(error);
        throw new Error(`poph control ${command} failed: ${message} ${stderr}`.trim());
    }
}

export function electronEnv(): Record<string, string> {
    const env: Record<string, string> = {};
    for (const [name, value] of Object.entries(process.env)) {
        if (typeof value === "string") {
            env[name] = value;
        }
    }
    env["DISPLAY"] = typeof env["DISPLAY"] === "string" && env["DISPLAY"] !== "" ? env["DISPLAY"] : ":0";
    env["LANG"] = "en_US.UTF-8";
    env["LC_ALL"] = "en_US.UTF-8";
    env["PATH"] = `${requireEnv("POPH_SMOKE_FAKE_BIN")}:${env["PATH"] ?? ""}`;
    if (typeof process.env.POPH_SMOKE_SERVER_BIN === "string" && process.env.POPH_SMOKE_SERVER_BIN !== "") {
        env["POPH_SERVER_BIN_DIR"] = process.env.POPH_SMOKE_SERVER_BIN;
    }
    env["POPH_SMOKE_OPEN_LOG"] = openLogPath();
    env["POPH_SMOKE_FAKE_NOTIFIER_LOG"] = notifierLogPath(tempRoot());
    const electronTmp = join(tempRoot(), "electron-tmp");
    mkdirSync(electronTmp, { recursive: true });
    env["TMPDIR"] = electronTmp;
    return env;
}

export async function launchDesktopApp(
    profile: ServerProfile,
    userDataPath: string,
    options: LaunchOptions = {},
): Promise<ElectronApplication> {
    const profileDir =
        profile === "prompt"
            ? requireEnv("POPH_SMOKE_PROMPT_PROFILE")
            : profile === "local"
              ? requireEnv("POPH_SMOKE_LOCAL_PROFILE")
              : requireEnv("POPH_SMOKE_FIXED_PROFILE");
    mkdirSync(userDataPath, { recursive: true });
    const args = [
        requireEnv("POPH_SMOKE_APP_ASAR"),
        "--pop-product",
        profileDir,
        "--pop-user-data",
        userDataPath,
    ];
    if (typeof options.serverDataDir === "string" && options.serverDataDir !== "") {
        mkdirSync(options.serverDataDir, { recursive: true });
        args.push("--pop-server-data", options.serverDataDir);
    }
    const app = await electron.launch({
        args,
        cwd: DESKTOP_DIR(),
        chromiumSandbox: true,
        timeout: 30_000,
        env: electronEnv(),
    });
    return trackApp(app);
}

export const isConnectPage = (url: string): boolean => url.startsWith("app://local/connect.html");
export const isOfflinePage = (url: string): boolean => url.startsWith("app://local/offline.html");
export const isSetupPage = (url: string): boolean => url.startsWith("app://local/setup.html");
export const isLocalServerPage = (url: string): boolean => url.startsWith("app://local/local-server.html");

export function isRemoteUrl(url: string, origin: string = serverOrigin()): boolean {
    return url === origin || url.startsWith(`${origin}/`);
}

export function findPage(app: ElectronApplication, matches: (url: string) => boolean): Page | undefined {
    return app.windows().find((page) => matches(page.url()));
}

export async function waitForPage(
    app: ElectronApplication,
    matches: (url: string) => boolean,
    label: string,
    timeoutMs = 30_000,
): Promise<Page> {
    const deadline = Date.now() + timeoutMs;
    let last = "";
    while (Date.now() < deadline) {
        const page = findPage(app, matches);
        if (page !== undefined) {
            return page;
        }
        last = app.windows().map((item) => item.url()).join(", ");
        await delay(100);
    }
    throw new Error(`Timed out waiting for the ${label}; open windows: [${last}]`);
}

export function windowUrls(app: ElectronApplication): string[] {
    return app.windows().map((page) => page.url());
}

export async function expectConsoleLogin(page: Page): Promise<void> {
    await expect(page.getByRole("heading", { level: 1, name: "Sign in to the Console" })).toBeVisible({
        timeout: 30_000,
    });
    await expect(page.getByLabel("Installation token")).toBeVisible();
    await expect(page.getByRole("button", { name: "Sign in" })).toBeVisible();
}

export async function waitForConnectPage(app: ElectronApplication): Promise<Page> {
    const connect = await waitForPage(app, isConnectPage, "connect page");
    await connect.getByLabel("Server address").waitFor({ state: "visible", timeout: 30_000 });
    return connect;
}

export async function fillExact(locator: Locator, value: string): Promise<void> {
    for (let attempt = 0; attempt < 4; attempt += 1) {
        await locator.fill(value);
        if ((await locator.inputValue()) === value) {
            return;
        }
        await delay(150);
    }
    expect(await locator.inputValue()).toBe(value);
}

export async function fillSecretExact(locator: Locator, value: string): Promise<void> {
    for (let attempt = 0; attempt < 4; attempt += 1) {
        await locator.fill(value);
        if ((await locator.inputValue()) === value) {
            return;
        }
        await delay(150);
    }
    throw new Error("secret field did not hold the entered value");
}

export async function connectToServer(
    app: ElectronApplication,
    address: string = serverHost(),
): Promise<{ connect: Page; remote: Page }> {
    const connect = await waitForConnectPage(app);
    await fillExact(connect.getByLabel("Server address"), address);
    await connect.getByRole("button", { name: "Connect" }).click();
    const remote = await waitForPage(app, (url) => isRemoteUrl(url), "remote Console");
    return { connect, remote };
}

export async function browserWindowCount(app: ElectronApplication): Promise<number> {
    return app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows().length);
}

export async function childViewCounts(app: ElectronApplication): Promise<number[]> {
    return app.evaluate(({ BrowserWindow }) => BrowserWindow.getAllWindows().map((window) => window.contentView.children.length));
}

export async function waitForChildViews(app: ElectronApplication, expected: number, timeoutMs = 20_000): Promise<void> {
    await expect
        .poll(async () => childViewCounts(app), { timeout: timeoutMs })
        .toEqual([expected]);
}

export async function webContentsUrls(app: ElectronApplication): Promise<string[]> {
    return app.evaluate(({ webContents }) => webContents.getAllWebContents().map((contents) => contents.getURL()));
}

export async function menuHasItem(app: ElectronApplication, id: string): Promise<boolean> {
    return app.evaluate(({ Menu }, itemId) => {
        const menu = Menu.getApplicationMenu();
        return menu !== null && menu.getMenuItemById(itemId) !== null;
    }, id);
}

export async function clickMenuItem(app: ElectronApplication, id: string): Promise<void> {
    await app.evaluate(({ Menu }, itemId) => {
        const menu = Menu.getApplicationMenu();
        const item = menu === null ? null : menu.getMenuItemById(itemId);
        if (item === null) {
            throw new Error(`menu item not found: ${itemId}`);
        }
        item.click();
    }, id);
}

export async function topLevelMenuLabels(app: ElectronApplication): Promise<string[]> {
    return app.evaluate(({ Menu }) => {
        const menu = Menu.getApplicationMenu();
        return menu === null ? [] : menu.items.map((item) => item.label || item.role || "");
    });
}

export async function allMenuLabels(app: ElectronApplication): Promise<string[]> {
    return app.evaluate(({ Menu }) => {
        const menu = Menu.getApplicationMenu();
        if (menu === null) {
            return [];
        }
        const collect = (items: typeof menu.items): string[] => {
            const labels: string[] = [];
            for (const item of items) {
                const label = item.label || item.role || "";
                if (label !== "") {
                    labels.push(label);
                }
                if (item.submenu) {
                    labels.push(...collect(item.submenu.items));
                }
            }
            return labels;
        };
        return collect(menu.items);
    });
}

export function readOpenLog(): string[] {
    const path = openLogPath();
    if (!existsSync(path)) {
        return [];
    }
    return readFileSync(path, "utf8")
        .split("\n")
        .map((line) => line.trim())
        .filter((line) => line !== "");
}

export async function waitForOpenedUrl(url: string, timeoutMs = 15_000): Promise<void> {
    await expect.poll(() => readOpenLog().includes(url), { timeout: timeoutMs }).toBe(true);
}

export async function recordProfile(testInfo: TestInfo, profile: ServerProfile): Promise<void> {
    await testInfo.attach("serverProfile", {
        body: Buffer.from(profile, "utf8"),
        contentType: "application/x-smoke-profile",
    });
}

async function applyLocalTheme(page: Page, theme: "dark" | "light"): Promise<void> {
    await page.emulateMedia({ colorScheme: theme });
    await page.waitForFunction(
        (value) => document.documentElement.dataset.theme === value,
        theme,
        { polling: 100, timeout: 20_000 },
    );
}

async function applyConsoleTheme(page: Page, theme: "dark" | "light"): Promise<void> {
    await page.emulateMedia({ colorScheme: theme });
    const current = await page.evaluate(() => document.documentElement.getAttribute("data-theme"));
    if (current !== theme) {
        await page.evaluate((value) => window.localStorage.setItem("poph-console.theme", value), theme);
        await page.reload({ waitUntil: "domcontentloaded" });
        await page
            .getByRole("heading", { level: 1, name: "Sign in to the Console" })
            .waitFor({ state: "visible", timeout: 30_000 });
    }
    await page.waitForFunction(
        (value) => document.documentElement.getAttribute("data-theme") === value,
        theme,
        { polling: 100, timeout: 20_000 },
    );
}

async function captureThemed(
    page: Page,
    testInfo: TestInfo,
    baseName: string,
    theme: "dark" | "light",
    scheme: "local" | "console",
): Promise<string> {
    if (scheme === "local") {
        await applyLocalTheme(page, theme);
    } else {
        await applyConsoleTheme(page, theme);
    }
    const dir = join(outDir(), "screenshots");
    mkdirSync(dir, { recursive: true });
    const fileName = `${baseName}-${theme}.png`;
    const filePath = join(dir, fileName);
    await page.screenshot({ path: filePath });
    const relative = `screenshots/${fileName}`;
    await testInfo.attach(`screenshot:${fileName}`, { path: filePath, contentType: "image/png" });
    await testInfo.attach(`smoke-screenshot:${fileName}`, {
        body: Buffer.from(JSON.stringify({ name: fileName, path: relative }), "utf8"),
        contentType: "application/x-smoke-screenshot",
    });
    return relative;
}

export async function captureLocal(
    page: Page,
    testInfo: TestInfo,
    baseName: string,
    theme: "dark" | "light",
): Promise<string> {
    return captureThemed(page, testInfo, baseName, theme, "local");
}

export async function captureConsole(
    page: Page,
    testInfo: TestInfo,
    baseName: string,
    theme: "dark" | "light",
): Promise<string> {
    return captureThemed(page, testInfo, baseName, theme, "console");
}

export async function captureConsoleSignedIn(
    page: Page,
    testInfo: TestInfo,
    baseName: string,
    theme: "dark" | "light",
): Promise<string> {
    await page.emulateMedia({ colorScheme: theme });
    const current = await page.evaluate(() => document.documentElement.getAttribute("data-theme"));
    if (current !== theme) {
        await page.evaluate((value) => window.localStorage.setItem("poph-console.theme", value), theme);
        await page.reload({ waitUntil: "domcontentloaded" });
        await page.getByRole("link", { name: "Assistants" }).waitFor({ state: "visible", timeout: 30_000 });
    }
    await page.waitForFunction(
        (value) => document.documentElement.getAttribute("data-theme") === value,
        theme,
        { polling: 100, timeout: 20_000 },
    );
    const dir = join(outDir(), "screenshots");
    mkdirSync(dir, { recursive: true });
    const fileName = `${baseName}-${theme}.png`;
    const filePath = join(dir, fileName);
    await page.screenshot({ path: filePath });
    const relative = `screenshots/${fileName}`;
    await testInfo.attach(`screenshot:${fileName}`, { path: filePath, contentType: "image/png" });
    await testInfo.attach(`smoke-screenshot:${fileName}`, {
        body: Buffer.from(JSON.stringify({ name: fileName, path: relative }), "utf8"),
        contentType: "application/x-smoke-screenshot",
    });
    return relative;
}
