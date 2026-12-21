import { existsSync, mkdirSync, readFileSync, readdirSync } from "node:fs";
import { connect, createServer, type Socket } from "node:net";
import { join } from "node:path";
import { expect, type ElectronApplication, type Page } from "@playwright/test";
import { startFakeLlm } from "../fake-llm.mjs";
import {
    delay,
    fillExact,
    fillSecretExact,
    isLocalServerPage,
    isSetupPage,
    launchDesktopApp,
    requireEnv,
    userDataDir,
    waitForPage,
} from "./desktop";

export type FakeLlm = {
    url: string;
    model: string;
    reply: string;
    key: string;
    requests: () => Array<{ kind: string; model?: string; stream?: boolean; authorization: boolean }>;
    stop: () => Promise<void>;
};

export async function startSmokeFakeLlm(): Promise<FakeLlm> {
    const start = startFakeLlm as unknown as () => Promise<FakeLlm>;
    return start();
}

export function serverDataDir(name: string): string {
    const dir = join(requireEnv("POPH_SMOKE_SERVERDATA_ROOT"), name);
    mkdirSync(dir, { recursive: true });
    return dir;
}

export async function launchLocalApp(name: string): Promise<{ app: ElectronApplication; userData: string; serverData: string }> {
    const userData = userDataDir(name);
    const serverData = serverDataDir(name);
    const app = await launchDesktopApp("local", userData, { serverDataDir: serverData });
    return { app, userData, serverData };
}

export async function waitForSetupPage(app: ElectronApplication): Promise<Page> {
    const page = await waitForPage(app, isSetupPage, "setup page");
    await page.getByRole("heading", { level: 1 }).first().waitFor({ state: "visible", timeout: 30_000 });
    return page;
}

export async function waitForLocalServerPage(app: ElectronApplication): Promise<Page> {
    const page = await waitForPage(app, isLocalServerPage, "local server page");
    await page.getByRole("heading", { level: 1, name: "Local server" }).waitFor({ state: "visible", timeout: 30_000 });
    return page;
}

export type LocalStateFile = {
    status: string;
    port: number | null;
    version: string | null;
};

export function readLocalStateFile(serverDir: string): LocalStateFile {
    const parsed = JSON.parse(readFileSync(join(serverDir, "state.json"), "utf8")) as Record<string, unknown>;
    return {
        status: typeof parsed["status"] === "string" ? parsed["status"] : "",
        port: typeof parsed["port"] === "number" ? parsed["port"] : null,
        version: typeof parsed["version"] === "string" ? parsed["version"] : null,
    };
}

export function localOriginFor(serverDir: string): string {
    const state = readLocalStateFile(serverDir);
    if (state.port === null) {
        throw new Error(`local state in ${serverDir} has no port`);
    }
    return `http://127.0.0.1:${state.port}`;
}

export async function expectHealthz(origin: string): Promise<void> {
    const deadline = Date.now() + 30_000;
    let lastStatus = 0;
    while (Date.now() < deadline) {
        try {
            const response = await fetch(`${origin}/healthz`, { signal: AbortSignal.timeout(2000) });
            await response.text();
            lastStatus = response.status;
            if (response.status === 200) {
                return;
            }
        } catch {
            lastStatus = 0;
        }
        await delay(250);
    }
    throw new Error(`healthz did not answer 200 at ${origin} (last status ${lastStatus})`);
}

export async function expectPortClosed(port: number): Promise<void> {
    const deadline = Date.now() + 20_000;
    while (Date.now() < deadline) {
        const closed = await new Promise<boolean>((resolvePromise) => {
            const client: Socket = connect({ host: "127.0.0.1", port });
            const done = (value: boolean): void => {
                client.destroy();
                resolvePromise(value);
            };
            client.once("connect", () => done(false));
            client.once("error", () => done(true));
            client.setTimeout(1000, () => done(true));
        });
        if (closed) {
            return;
        }
        await delay(250);
    }
    throw new Error(`port ${port} is still open`);
}

export function pophPidsForConfig(configPath: string): number[] {
    if (process.platform !== "linux") {
        return [];
    }
    const pids: number[] = [];
    for (const entry of readdirSync("/proc")) {
        if (!/^\d+$/.test(entry)) {
            continue;
        }
        const pid = Number(entry);
        if (pid === process.pid) {
            continue;
        }
        try {
            const raw = readFileSync(join("/proc", entry, "cmdline"), "utf8");
            const args = raw.split("\0").filter((part) => part !== "");
            if (args.includes(configPath)) {
                pids.push(pid);
            }
        } catch {
            void 0;
        }
    }
    return pids;
}

export async function expectNoLocalPophProcess(serverDir: string): Promise<void> {
    const configPath = join(serverDir, "poph.toml");
    const deadline = Date.now() + 20_000;
    let found: number[] = [];
    while (Date.now() < deadline) {
        found = pophPidsForConfig(configPath);
        if (found.length === 0) {
            return;
        }
        await delay(250);
    }
    throw new Error(`local poph process still running for ${configPath}: ${found.join(", ")}`);
}

export async function occupyDefaultLocalPorts(): Promise<() => Promise<void>> {
    const bound: Array<{ close: (callback: () => void) => void }> = [];
    for (let port = 7480; port <= 7499; port += 1) {
        const server = createServer();
        const ok = await new Promise<boolean>((resolvePromise) => {
            server.once("error", () => resolvePromise(false));
            server.listen(port, "127.0.0.1", () => resolvePromise(true));
        });
        if (ok) {
            bound.push(server);
        }
    }
    return async () => {
        for (const server of bound) {
            await new Promise<void>((resolvePromise) => {
                server.close(() => resolvePromise());
            });
        }
    };
}

export async function expectConsoleSignedIn(page: Page): Promise<void> {
    await expect(page.getByRole("link", { name: "Assistants" })).toBeVisible({ timeout: 30_000 });
    await expect(page.getByRole("heading", { level: 1, name: "Sign in to the Console" })).toHaveCount(0);
    expect(new URL(page.url()).pathname).not.toBe("/login");
}

export async function quitDesktopApp(app: ElectronApplication): Promise<void> {
    await app.evaluate(({ app: electronApp }) => {
        electronApp.quit();
    });
}

export type SetupDriverOptions = {
    organizationName?: string;
    fakeLlm?: FakeLlm | null;
    captureStep?: (step: string, page: Page) => Promise<void>;
};

export async function chooseLocalAndCompleteSetup(
    page: Page,
    options: SetupDriverOptions = {},
): Promise<Page> {
    const capture = options.captureStep;
    await page.getByRole("button", { name: /Use this computer as the server/ }).click();
    await page.getByRole("button", { name: "Continue", exact: true }).click();
    await page.getByRole("heading", { level: 1, name: "Checking this computer" }).waitFor({ timeout: 30_000 });
    const continueCheck = page.getByRole("button", { name: "Continue", exact: true });
    await expect(continueCheck).toBeEnabled({ timeout: 60_000 });
    if (capture !== undefined) {
        await capture("check", page);
    }
    await continueCheck.click();
    await finishSetupFromOrgStep(page, options);
}

export async function finishSetupFromOrgStep(page: Page, options: SetupDriverOptions = {}): Promise<Page> {
    const capture = options.captureStep;
    await page.getByRole("heading", { level: 1, name: "Your organization" }).waitFor({ timeout: 30_000 });
    if (capture !== undefined) {
        await capture("org", page);
    }
    await fillExact(
        page.getByLabel("Organization name"),
        options.organizationName ?? "Smoke Organization",
    );
    await page.getByRole("button", { name: "Continue", exact: true }).click();
    await page.getByRole("heading", { level: 1, name: "Connect an AI model" }).waitFor({ timeout: 30_000 });
    if (options.fakeLlm !== undefined && options.fakeLlm !== null) {
        const stub = options.fakeLlm;
        await fillExact(page.getByLabel("Provider address"), stub.url);
        await fillExact(page.getByLabel("Model name"), stub.model);
        await fillSecretExact(page.getByLabel("API key"), stub.key);
        await page.getByRole("button", { name: "Test connection" }).click();
        await expect(page.getByText(new RegExp(`Connected to ${stub.model}`))).toBeVisible({ timeout: 20_000 });
    }
    if (capture !== undefined) {
        await capture("ai", page);
    }
    if (options.fakeLlm !== undefined && options.fakeLlm !== null) {
        await page.getByRole("button", { name: "Continue", exact: true }).click();
    } else {
        await page.getByRole("button", { name: "Configure later" }).click();
    }
    await page.getByRole("heading", { level: 1, name: "Enable knowledge search" }).waitFor({ timeout: 30_000 });
    if (capture !== undefined) {
        await capture("knowledge", page);
    }
    await page.getByRole("button", { name: /Set up later/ }).click();
    await page.getByRole("button", { name: "Start installation" }).click();
    await page.getByRole("heading", { level: 1, name: "Setting up your local server" }).waitFor({ timeout: 30_000 });
    if (capture !== undefined) {
        await capture("installing", page);
    }
    await page
        .getByRole("heading", { level: 1, name: "Your server is running on this computer" })
        .waitFor({ timeout: 180_000 });
    if (capture !== undefined) {
        await capture("done", page);
    }
    const startAtLogin = page.getByLabel(/Start POP Harness when I sign in/);
    if (await startAtLogin.isChecked()) {
        await startAtLogin.click();
    }
    await page.getByRole("button", { name: "Open Console" }).click();
    return page;
}

export function localSetupStateExists(serverDir: string): boolean {
    return existsSync(join(serverDir, "poph.toml")) && existsSync(join(serverDir, "state.json"));
}
