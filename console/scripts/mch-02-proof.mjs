import { createServer } from "node:http";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const CHROME = "/opt/google/chrome/chrome";
const scriptDir = path.dirname(fileURLToPath(import.meta.url));
const distDir = path.resolve(scriptDir, "..", "dist");
const outArg = process.argv.indexOf("--out");
if (outArg < 0 || !process.argv[outArg + 1]) {
    process.stderr.write("mch-02-proof: --out <dir> is required\n");
    process.exit(2);
}
const outDir = path.resolve(process.argv[outArg + 1]);
await mkdir(outDir, { recursive: true });

const NOW = Date.UTC(2026, 11, 18, 12, 0, 0);
const ORG = {
    id: "org_1",
    name: "Aurora Clinic",
    slug: "aurora-clinic",
    status: "active",
    config: {},
    version: 1,
    created_at: NOW - 86_400_000,
    updated_at: NOW - 3_600_000,
};
const HEALTH = {
    status: "ok",
    version: "0.4.2",
    uptime_seconds: 10,
    databases: { harness: 1, rag: 1 },
};

const CONTENT_TYPES = {
    ".html": "text/html; charset=utf-8",
    ".js": "text/javascript; charset=utf-8",
    ".css": "text/css; charset=utf-8",
    ".json": "application/json; charset=utf-8",
    ".svg": "image/svg+xml",
    ".png": "image/png",
    ".ico": "image/x-icon",
    ".webmanifest": "application/manifest+json",
    ".woff2": "font/woff2",
    ".woff": "font/woff",
    ".ttf": "font/ttf",
    ".map": "application/json",
};

function jsonResponse(route, body, status = 200) {
    return route.fulfill({
        status,
        contentType: "application/json",
        body: JSON.stringify(body),
    });
}

function serveStatic() {
    return new Promise((resolve) => {
        const server = createServer(async (request, response) => {
            const url = new URL(request.url ?? "/", "http://127.0.0.1");
            const relative = decodeURIComponent(url.pathname) === "/" ? "/index.html" : url.pathname;
            const target = path.resolve(distDir, `.${relative}`);
            let file = target;
            let data;
            try {
                if (!file.startsWith(distDir)) throw new Error("outside dist");
                data = await readFile(file);
            } catch {
                file = path.join(distDir, "index.html");
                data = await readFile(file);
            }
            response.writeHead(200, {
                "content-type": CONTENT_TYPES[path.extname(file)] ?? "application/octet-stream",
                "cache-control": "no-store",
            });
            response.end(data);
        });
        server.listen(0, "127.0.0.1", () => {
            const address = server.address();
            const port = typeof address === "object" && address !== null ? address.port : 0;
            resolve({ server, baseUrl: `http://127.0.0.1:${port}` });
        });
    });
}

async function handleApi(route) {
    const url = new URL(route.request().url());
    const pathname = url.pathname;
    if (pathname === "/admin/v1/ui-config") {
        return jsonResponse(route, {
            product_name: "POP Harness",
            auth_mode: "token",
            pop_auth: false,
            pop_flow: false,
            modules: [],
            default_locale: "en-US",
        });
    }
    if (pathname === "/healthz") return jsonResponse(route, HEALTH);
    if (pathname.endsWith("/events")) {
        return route.fulfill({
            status: 200,
            contentType: "text/event-stream",
            body: "",
        });
    }
    if (pathname === "/admin/v1/orgs") {
        return jsonResponse(route, { items: [ORG], next_cursor: null });
    }
    if (pathname === `/admin/v1/orgs/${ORG.id}`) return jsonResponse(route, ORG);
    if (pathname.endsWith("/conversations/department-counts")) {
        return jsonResponse(route, { departments: [] });
    }
    if (pathname.includes("/conversations")) {
        return jsonResponse(route, {
            items: [],
            next_cursor: null,
            counts: { all: 0, queue: 0, mine: 0, ai: 0, unread: 0, closed: 0 },
        });
    }
    if (pathname.endsWith("/departments")) return jsonResponse(route, { items: [], next_cursor: null });
    if (pathname.endsWith("/integrations")) return jsonResponse(route, { items: [], next_cursor: null });
    if (pathname.endsWith("/knowledge") || pathname.includes("/knowledge/")) {
        return jsonResponse(route, { items: [], next_cursor: null });
    }
    if (pathname.endsWith("/products") || pathname.includes("/products/")) {
        return jsonResponse(route, { items: [], next_cursor: null });
    }
    if (pathname.endsWith("/agents") || pathname.includes("/agents/")) {
        return jsonResponse(route, { items: [], next_cursor: null });
    }
    if (pathname.endsWith("/department-invites")) {
        return jsonResponse(route, { items: [], next_cursor: null });
    }
    if (pathname.endsWith("/capabilities")) {
        return jsonResponse(route, {
            llm: { configured: false, default_model: null },
            search: { ready: false },
            handoff: { native_tool: false },
        });
    }
    return jsonResponse(route, {});
}

const { server, baseUrl } = await serveStatic();
const browser = await chromium.launch({
    executablePath: CHROME,
    headless: true,
    args: ["--no-sandbox", "--disable-gpu"],
});
const results = [];
try {
    for (const theme of ["dark", "light"]) {
        for (const viewport of [
            { name: "1440", width: 1440, height: 900 },
            { name: "390", width: 390, height: 844 },
        ]) {
            const context = await browser.newContext({
                viewport: { width: viewport.width, height: viewport.height },
            });
            await context.addInitScript(
                (data) => {
                    window.sessionStorage.setItem(
                        "poph-console.sessao",
                        JSON.stringify({ token: "pophg_test", scope: "global", orgs: [data.org] }),
                    );
                    window.localStorage.setItem("poph-console.theme", data.theme);
                    window.localStorage.setItem("poph-console.locale", "en-US");
                    window.localStorage.setItem("poph-console.rail", "expanded");
                },
                { org: ORG, theme },
            );
            const page = await context.newPage();
            await page.route("**/*", (route) => {
                const url = new URL(route.request().url());
                if (url.origin !== baseUrl) return route.continue();
                if (
                    url.pathname.startsWith("/admin/") ||
                    url.pathname === "/healthz" ||
                    url.pathname === "/metrics"
                ) {
                    return handleApi(route);
                }
                return route.continue();
            });
            await page.goto(`${baseUrl}/orgs/${ORG.id}/inicio`, {
                waitUntil: "domcontentloaded",
            });
            await page.waitForTimeout(1200);
            const trigger = page.locator('button[aria-label="Account · Account menu"]').first();
            if (viewport.width <= 768) {
                const openNav = page.locator("button.poph-app__menu");
                if (await openNav.isVisible().catch(() => false)) await openNav.dispatchEvent("click");
                await page.waitForTimeout(300);
            }
            await trigger.waitFor({ state: "attached", timeout: 15000 });
            await trigger.dispatchEvent("click");
            const menu = page.locator('[role="menu"].poph-account-menu');
            await menu.waitFor({ state: "visible", timeout: 10000 });
            const notifications = page.getByRole("menuitem", { name: /^Notifications: / });
            const sound = page.getByRole("menuitem", { name: /^Sound: / });
            const notificationsLabel = await notifications.textContent();
            const soundLabel = await sound.textContent();
            const shot = path.join(
                outDir,
                `account-menu-${theme}-${viewport.name}.png`,
            );
            await page.screenshot({ path: shot, fullPage: false });
            results.push({
                theme,
                viewport: viewport.name,
                notificationsLabel,
                soundLabel,
                screenshot: shot,
                pass: Boolean(notificationsLabel && soundLabel),
            });
            await context.close();
        }
    }
} finally {
    await browser.close();
    server.close();
}
const summary = { generated_at: new Date().toISOString(), base_url: baseUrl, results };
await writeFile(path.join(outDir, "mch-02-proof.json"), JSON.stringify(summary, null, 2));
for (const item of results) {
    process.stdout.write(
        `${item.pass ? "PASS" : "FAIL"} ${item.theme} ${item.viewport} ${item.notificationsLabel} / ${item.soundLabel} -> ${item.screenshot}\n`,
    );
}
if (results.some((item) => !item.pass)) process.exit(1);
