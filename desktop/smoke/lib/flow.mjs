import { existsSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { inspect } from "node:util";
import { role } from "./page.mjs";

export function escapeRegex(value) {
    return String(value).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export function isConnectUrl(url) {
    return url.startsWith("tauri://localhost/connect.html");
}

export function isOfflineUrl(url) {
    return url.startsWith("tauri://localhost/offline.html");
}

export function isSetupUrl(url) {
    return url.startsWith("tauri://localhost/setup.html");
}

export function isLocalServerUrl(url) {
    return url.startsWith("tauri://localhost/local-server.html");
}

export function isRemoteUrl(url, origin) {
    return url === origin || url.startsWith(`${origin}/`);
}

export async function waitForConnectPage(page, options = {}) {
    await page.waitForUrl((url) => isConnectUrl(url), {
        timeout: options.timeout ?? 30000,
        label: "connect page",
    });
    await page.waitFor("return document.readyState === 'complete' && typeof window.desktop === 'object' && window.desktop !== null;", [], {
        timeout: options.timeout ?? 30000,
        label: "desktop bridge on connect page",
    });
    await page.waitVisible(role("textbox", "Server address"), { timeout: options.timeout ?? 30000 });
    return page;
}

export async function waitForSetupPage(page, options = {}) {
    await page.waitForUrl((url) => isSetupUrl(url), {
        timeout: options.timeout ?? 30000,
        label: "setup page",
    });
    await page.waitFor("return document.readyState === 'complete' && typeof window.desktop === 'object' && window.desktop !== null;", [], {
        timeout: options.timeout ?? 30000,
        label: "desktop bridge on setup page",
    });
    await page.waitVisible(role("heading", null), { timeout: options.timeout ?? 30000 });
    return page;
}

export async function expectConsoleLogin(page, options = {}) {
    await page.waitRole("heading", "Sign in to the Console", {
        exact: true,
        timeout: options.timeout ?? 30000,
    });
    await page.waitVisible(role("textbox", "Installation token"));
    await page.waitVisible(role("button", "Sign in", { exact: true }));
}

export async function expectConsoleSignedIn(page, options = {}) {
    await page.waitVisible(role("link", "Assistants"), { timeout: options.timeout ?? 30000 });
    const loginCount = await page.count(role("heading", "Sign in to the Console", { exact: true }));
    if (loginCount !== 0) {
        throw new Error("the Console still shows the login heading");
    }
    const url = await page.url();
    if (new URL(url).pathname === "/login") {
        throw new Error(`the Console is still on the login path: ${url}`);
    }
}

export async function connectToServer(page, origin, address) {
    await waitForConnectPage(page);
    await page.fillLabel("Server address", address);
    await page.clickRole("button", "Connect", { exact: true });
    await page.waitForUrl((url) => isRemoteUrl(url, origin), {
        timeout: 30000,
        label: "remote Console",
    });
}

export async function menuState(page) {
    return page.invoke("smoke_menu_state", {});
}

export async function menuEvent(page, action) {
    return page.invoke("smoke_menu_event", { action });
}

export async function windowState(page) {
    return page.invoke("smoke_window_state", {});
}

export async function waitWindowTitle(page, expected, timeoutMs = 10000) {
    const deadline = Date.now() + timeoutMs;
    let last = null;
    while (Date.now() < deadline) {
        try {
            last = await windowState(page);
            if (last && last.title === expected) {
                return last;
            }
        } catch (error) {
            last = error instanceof Error ? error.message : String(error);
        }
        await delay(120);
    }
    throw new Error(`window title did not become ${JSON.stringify(expected)}; last=${inspect(last)}`);
}

export async function quitSession(entry, timeoutMs = 20000) {
    const { page, session } = entry;
    try {
        await menuEvent(page, "quit");
    } catch {
        await session.close();
        return;
    }
    await session.waitForExit(timeoutMs);
    await session.close();
}

export async function withApp(ctx, options, callback) {
    const entry = await ctx.launch(options);
    try {
        return await callback(entry);
    } finally {
        await entry.session.close();
    }
}

async function takeScreenshot(page, ctx, baseName, theme) {
    const dir = join(ctx.out, "screenshots");
    mkdirSync(dir, { recursive: true });
    const fileName = `${baseName}-${theme}.png`;
    const filePath = join(dir, fileName);
    await page.driver.screenshot(filePath);
    const relative = `screenshots/${fileName}`;
    if (ctx.current && Array.isArray(ctx.current.screenshots)) {
        ctx.current.screenshots.push(relative);
    }
    return relative;
}

export async function captureLocal(page, ctx, baseName, theme) {
    await page.setLocalTheme(theme);
    await page.waitFor("return document.documentElement.dataset.theme === __args[0];", [theme], {
        timeout: 10000,
        label: `local theme ${theme}`,
    });
    await delay(120);
    return takeScreenshot(page, ctx, baseName, theme);
}

export async function captureConsole(page, ctx, baseName, theme) {
    await page.setConsoleTheme(theme);
    await expectConsoleLogin(page);
    await delay(120);
    return takeScreenshot(page, ctx, baseName, theme);
}

export async function captureConsoleSignedIn(page, ctx, baseName, theme) {
    await page.setConsoleTheme(theme);
    await expectConsoleSignedIn(page);
    await delay(120);
    return takeScreenshot(page, ctx, baseName, theme);
}

export async function capturePlain(page, ctx, baseName) {
    await delay(120);
    return takeScreenshot(page, ctx, baseName, "shot");
}

export async function finishSetupFromOrgStep(page, ctx, options = {}) {
    const capture = options.captureStep;
    const stub = options.fakeLlm ?? null;
    await page.waitRole("heading", "Your organization", { exact: true, timeout: 30000 });
    if (capture !== undefined) {
        await capture("org", page);
    }
    await page.fillLabel("Organization name", options.organizationName ?? "Smoke Organization");
    await page.clickRole("button", "Continue", { exact: true });
    await page.waitRole("heading", "Connect an AI model", { exact: true, timeout: 30000 });
    if (stub !== null) {
        await page.fillLabel("Provider address", stub.url);
        await page.fillLabel("Model name", stub.model);
        await page.fillLabel("API key", stub.key);
        await page.clickRole("button", "Test connection", { exact: true });
        await page.waitText({ regex: `Connected to ${escapeRegex(stub.model)}` }, { timeout: 20000 });
        if (capture !== undefined) {
            await capture("ai", page);
        }
        await page.clickRole("button", "Continue", { exact: true });
    } else {
        if (capture !== undefined) {
            await capture("ai", page);
        }
        await page.clickRole("button", "Configure later", { exact: true });
    }
    await page.waitRole("heading", "Enable knowledge search", { exact: true, timeout: 30000 });
    if (capture !== undefined) {
        await capture("knowledge", page);
    }
    await page.clickRole("radio", { regex: "Set up later" });
    await page.clickRole("button", "Start installation", { exact: true });
    await page.waitRole("heading", "Setting up your local server", { exact: true, timeout: 30000 });
    if (capture !== undefined) {
        await capture("installing", page);
    }
    await page.waitRole("heading", "Your server is running on this computer", {
        exact: true,
        timeout: 180000,
    });
    if (capture !== undefined) {
        await capture("done", page);
    }
    const startAtLogin = role("checkbox", { regex: "Start POP Harness" });
    if (await page.isChecked(startAtLogin)) {
        await page.click(startAtLogin);
    }
    await page.clickRole("button", "Open Console", { exact: true });
}

export async function chooseLocalAndCompleteSetup(page, ctx, options = {}) {
    const capture = options.captureStep;
    await page.clickRole("radio", { regex: "Use this computer as the server" });
    await page.clickRole("button", "Continue", { exact: true });
    await page.waitRole("heading", "Checking this computer", { exact: true, timeout: 30000 });
    const continueButton = role("button", "Continue", { exact: true });
    await page.waitEnabled(continueButton, { timeout: 60000 });
    if (capture !== undefined) {
        await capture("check", page);
    }
    await page.click(continueButton, { exact: true });
    await finishSetupFromOrgStep(page, ctx, options);
}

export function settingsPath(userData) {
    return join(userData, "settings.json");
}

export function exists(path) {
    return existsSync(path);
}
