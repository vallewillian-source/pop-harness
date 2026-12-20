import { createHash } from "node:crypto";
import { createServer } from "node:http";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const CHROME = process.env.CHROME_PATH || "/opt/google/chrome/chrome";
const scriptDir = path.dirname(fileURLToPath(import.meta.url));
const distDir = path.resolve(scriptDir, "..", "dist");
const outArg = process.argv.indexOf("--out");
if (outArg < 0 || !process.argv[outArg + 1]) {
    process.stderr.write("mcp-proof: --out <dir> is required\n");
    process.exit(2);
}
const outDir = path.resolve(process.argv[outArg + 1]);
await mkdir(outDir, { recursive: true });

const ORG = "org_1";
const NOW = Date.UTC(2026, 11, 20, 12, 0, 0);
const UI_CONFIG = {
    product_name: "POP Harness",
    logo_url: "",
    login_url: "",
    plans_url: "",
    return_param: "return_to",
    token_param: "token",
    help: { text: "", url: "" },
    theme: {},
    links: [],
    auth_mode: "token",
    pop_auth: false,
    pop_flow: false,
    default_locale: "en-US",
    max_file_bytes: 20_971_520,
    modules: [],
};
const ORG_RECORD = {
    id: ORG,
    name: "Aurora Clinic",
    slug: "aurora-clinic",
    status: "active",
    config: {},
    version: 1,
    created_at: NOW - 86_400_000,
    updated_at: NOW,
};
const TOOLSETS = [
    { id: "org", enabled: true, tools: 6, read_tools: 4, write_tools: 2, flags: [] },
    { id: "platform", enabled: true, tools: 4, read_tools: 2, write_tools: 2, flags: [] },
    {
        id: "inbox",
        enabled: true,
        tools: 18,
        read_tools: 6,
        write_tools: 12,
        flags: ["external", "destructive"],
    },
    {
        id: "internal",
        enabled: true,
        tools: 9,
        read_tools: 3,
        write_tools: 6,
        flags: ["destructive"],
    },
    {
        id: "agents",
        enabled: true,
        tools: 21,
        read_tools: 8,
        write_tools: 13,
        flags: ["destructive"],
    },
    {
        id: "agent_testing",
        enabled: false,
        tools: 5,
        read_tools: 3,
        write_tools: 2,
        flags: ["ai_cost"],
    },
    {
        id: "knowledge",
        enabled: true,
        tools: 10,
        read_tools: 4,
        write_tools: 6,
        flags: ["destructive"],
    },
    {
        id: "catalog",
        enabled: true,
        tools: 10,
        read_tools: 4,
        write_tools: 6,
        flags: ["destructive"],
    },
    {
        id: "team",
        enabled: true,
        tools: 13,
        read_tools: 5,
        write_tools: 8,
        flags: ["destructive"],
    },
    {
        id: "channels",
        enabled: true,
        tools: 21,
        read_tools: 7,
        write_tools: 14,
        flags: ["external", "destructive"],
    },
    {
        id: "flows",
        enabled: true,
        tools: 20,
        read_tools: 11,
        write_tools: 9,
        flags: ["destructive"],
    },
    {
        id: "cases",
        enabled: true,
        tools: 7,
        read_tools: 3,
        write_tools: 4,
        flags: ["destructive"],
    },
    { id: "analytics", enabled: true, tools: 4, read_tools: 4, write_tools: 0, flags: [] },
    { id: "events", enabled: true, tools: 1, read_tools: 1, write_tools: 0, flags: [] },
    {
        id: "access",
        enabled: true,
        tools: 3,
        read_tools: 1,
        write_tools: 2,
        flags: ["destructive"],
    },
];
const SETTINGS = {
    enabled: true,
    endpoint_url: "http://127.0.0.1:18491/mcp",
    external_actions: "confirm_when_supported",
    instance_enabled: true,
    limits: { max_upload_bytes: 10485760, rate_per_minute: 120, write_rate_per_minute: 30 },
    protocol_versions: ["2026-07-28", "2025-11-25"],
    server_version: "0.5.0",
    toolsets: TOOLSETS,
    version: 4,
};
const TOKENS = [
    {
        id: "tok_claude",
        org_id: ORG,
        label: "Claude Code",
        status: "active",
        created_at: NOW - 7_200_000,
        revoked_at: null,
        access_level: "read",
        audience: "mcp",
    },
    {
        id: "tok_codex",
        org_id: ORG,
        label: "Codex",
        status: "active",
        created_at: NOW - 86_400_000,
        revoked_at: null,
        access_level: "write",
        audience: "mcp",
    },
    {
        id: "tok_old",
        org_id: ORG,
        label: "Old key",
        status: "revoked",
        created_at: NOW - 604_800_000,
        revoked_at: NOW - 172_800_000,
        access_level: "admin",
        audience: "mcp",
    },
];
const ACTIVITY = [
    {
        id: "aud_4",
        action: "mcp.tool_call",
        actor_id: "tok_claude",
        actor_kind: "admin_token",
        created_at: NOW - 60_000,
        duration_ms: 18,
        entity: "mcp_tool",
        entity_id: "conversations_list",
        http_status: 200,
        key_label: "Claude Code",
        outcome: "success",
        tool: "conversations_list",
    },
    {
        id: "aud_3",
        action: "mcp.tool_call",
        actor_id: "tok_claude",
        actor_kind: "admin_token",
        created_at: NOW - 240_000,
        duration_ms: 9,
        entity: "mcp_tool",
        entity_id: "conversation_send_message",
        http_status: 403,
        key_label: "Claude Code",
        outcome: "insufficient_scope",
        tool: "conversation_send_message",
    },
    {
        id: "aud_2",
        action: "mcp.tool_call",
        actor_id: "tok_codex",
        actor_kind: "admin_token",
        created_at: NOW - 900_000,
        duration_ms: 22,
        entity: "mcp_tool",
        entity_id: "org_get",
        http_status: 200,
        key_label: "Codex",
        outcome: "success",
        tool: "org_get",
    },
    {
        id: "aud_1",
        action: "mcp.tool_call",
        actor_id: "tok_codex",
        actor_kind: "admin_token",
        created_at: NOW - 1_800_000,
        duration_ms: 14,
        entity: "mcp_tool",
        entity_id: "flows_list",
        http_status: 200,
        key_label: "Codex",
        outcome: "success",
        tool: "flows_list",
    },
];

function expectText(condition, label) {
    if (!condition) throw new Error(`check failed: ${label}`);
}

function jsonResponse(route, body, status = 200) {
    return route.fulfill({
        status,
        contentType: "application/json",
        body: JSON.stringify(body),
    });
}

function apiAnswer(method, url) {
    const pathname = url.pathname;
    if (pathname === "/admin/v1/ui-config") return { status: 200, body: UI_CONFIG };
    if (pathname === "/healthz") {
        return {
            status: 200,
            body: {
                status: "ok",
                version: "0.5.0",
                uptime_seconds: 3600,
                databases: { harness: 42, rag: 1 },
            },
        };
    }
    if (pathname === "/metrics") return { status: 200, text: "" };
    if (pathname === "/admin/v1/orgs") {
        return { status: 200, body: { items: [ORG_RECORD], next_cursor: null } };
    }
    if (pathname === `/admin/v1/orgs/${ORG}`) return { status: 200, body: ORG_RECORD };
    if (pathname === `/admin/v1/orgs/${ORG}/mcp/activity`) {
        return { status: 200, body: { items: ACTIVITY, next_cursor: null } };
    }
    if (pathname === `/admin/v1/orgs/${ORG}/mcp`) {
        if (method === "PUT") return { status: 200, body: { ...SETTINGS, version: 5 } };
        return { status: 200, body: SETTINGS };
    }
    if (pathname === `/admin/v1/orgs/${ORG}/tokens`) {
        return { status: 200, body: { items: TOKENS, next_cursor: null } };
    }
    if (pathname.endsWith("/events")) return { status: 200, text: "" };
    if (
        pathname === "/admin/v1/orgs/org_1/capabilities" ||
        pathname === `/admin/v1/orgs/${ORG}/capabilities`
    ) {
        return {
            status: 200,
            body: {
                llm: { configured: false, default_model: "" },
                search: { ready: false },
                handoff: { native_tool: false },
            },
        };
    }
    if (pathname.startsWith("/admin/") || pathname.startsWith("/v1/")) {
        return { status: 200, body: { items: [], next_cursor: null } };
    }
    return null;
}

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

function serveStatic() {
    return new Promise((resolve) => {
        const server = createServer(async (request, response) => {
            const url = new URL(request.url ?? "/", "http://127.0.0.1");
            const relative =
                decodeURIComponent(url.pathname) === "/" ? "/index.html" : url.pathname;
            const target = path.resolve(distDir, `.${relative}`);
            let file = target;
            let data;
            try {
                if (file !== distDir && !file.startsWith(distDir + path.sep)) {
                    throw new Error("outside dist");
                }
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

async function capture(browser, baseUrl, theme, viewport) {
    const context = await browser.newContext({
        viewport: { width: viewport.width, height: viewport.height },
        deviceScaleFactor: 1,
        locale: "en-US",
        timezoneId: "America/Sao_Paulo",
        reducedMotion: "reduce",
        hasTouch: viewport.mobile,
        isMobile: viewport.mobile,
    });
    await context.addInitScript(
        ({ theme, org }) => {
            window.sessionStorage.setItem(
                "poph-console.sessao",
                JSON.stringify({
                    token: "pophg_proof",
                    scope: "global",
                    kind: "token",
                    level: "admin",
                    orgs: [org],
                }),
            );
            window.localStorage.setItem("poph-console.theme", theme);
            window.localStorage.setItem("poph-console.locale", "en-US");
            window.localStorage.setItem("poph-console.rail", "expanded");
        },
        { theme, org: ORG_RECORD },
    );
    const page = await context.newPage();
    const pageErrors = [];
    page.on("pageerror", (error) => pageErrors.push(error.message));
    await page.route("**/*", (route) => {
        const url = new URL(route.request().url());
        if (url.origin !== baseUrl) return route.continue();
        if (
            !(
                url.pathname === "/healthz" ||
                url.pathname === "/metrics" ||
                url.pathname.startsWith("/admin/") ||
                url.pathname.startsWith("/v1/")
            )
        ) {
            return route.continue();
        }
        const answer = apiAnswer(route.request().method(), url);
        if (answer === null) return route.fulfill({ status: 404, body: "" });
        if (answer.text !== undefined) {
            return route.fulfill({
                status: answer.status,
                contentType: "text/plain; charset=utf-8",
                body: answer.text,
            });
        }
        if (answer.body === undefined) return route.fulfill({ status: answer.status, body: "" });
        return jsonResponse(route, answer.body, answer.status);
    });
    await page.goto(`${baseUrl}/orgs/${ORG}/empresa/mcp`, { waitUntil: "domcontentloaded" });
    await page.locator(".poph-mcp").first().waitFor({ state: "visible", timeout: 20_000 });
    await page.getByText("Recent activity").first().waitFor({ state: "visible", timeout: 20_000 });
    await page.getByText("conversations_list").first().waitFor({ state: "visible", timeout: 20_000 });
    await page.waitForTimeout(300);
    const contentHeight = await page.evaluate(() => {
        const main = document.querySelector(".poph-app__main");
        return Math.max(main ? main.scrollHeight : 0, window.innerHeight);
    });
    await page.setViewportSize({
        width: viewport.width,
        height: Math.min(Math.max(viewport.height, contentHeight + 60), 8000),
    });
    await page.evaluate(() => {
        window.scrollTo(0, 0);
        const main = document.querySelector(".poph-app__main");
        if (main) main.scrollTop = 0;
    });
    await page.waitForTimeout(200);
    const shotPath = path.join(outDir, `mcp-tab-${theme}-${viewport.width}.png`);
    const shot = await page.screenshot({ path: shotPath, fullPage: true });
    let checkError = "";
    try {
        expectText((await page.getByText("Enabled").count()) >= 1, "status enabled");
        expectText(
            (await page.getByText("http://127.0.0.1:18491/mcp").count()) >= 1,
            "endpoint url",
        );
        expectText((await page.getByText("Sends to customers").count()) >= 1, "flag chip");
        expectText((await page.getByText("Claude Code").count()) >= 1, "key row");
        expectText(
            (await page.getByRole("link", { name: "Open the MCP guide" }).count()) === 1,
            "docs link",
        );
        const overflow = await page.evaluate(() => {
            const main = document.querySelector(".poph-app__main");
            const documentOverflow = document.documentElement.scrollWidth - window.innerWidth;
            const mainOverflow = main ? main.scrollWidth - main.clientWidth : 0;
            return Math.max(documentOverflow, mainOverflow);
        });
        expectText(overflow <= 1, `no horizontal overflow (${overflow})`);
        if (viewport.mobile) {
            expectText(
                (await page.locator(".poph-mcp").getAttribute("data-layout")) === "narrow",
                "narrow layout class",
            );
            expectText((await page.locator("[data-key-id]").count()) === 3, "key cards");
        } else {
            expectText((await page.locator("table").count()) >= 2, "desktop tables");
        }
    } catch (error) {
        checkError = error instanceof Error ? error.message : String(error);
    }
    const digest = createHash("sha256").update(shot).digest("hex");
    await context.close();
    return {
        theme,
        width: viewport.width,
        height: viewport.height,
        screenshot: shotPath,
        sha256: digest,
        errors: pageErrors,
        checkError,
        pass: checkError === "" && pageErrors.length === 0,
    };
}

const { server, baseUrl } = await serveStatic();
const browser = await chromium.launch({
    executablePath: CHROME,
    headless: true,
    args: ["--no-sandbox", "--disable-gpu", "--force-device-scale-factor=1"],
});
const results = [];
try {
    for (const theme of ["dark", "light"]) {
        for (const viewport of [
            { width: 1440, height: 900, mobile: false },
            { width: 390, height: 844, mobile: true },
        ]) {
            results.push(await capture(browser, baseUrl, theme, viewport));
        }
    }
} finally {
    await browser.close();
    server.close();
}
const summary = { generated_at: new Date().toISOString(), base_url: baseUrl, results };
await writeFile(path.join(outDir, "mcp-proof.json"), `${JSON.stringify(summary, null, 2)}\n`);
for (const item of results) {
    process.stdout.write(
        `${item.pass ? "PASS" : "FAIL"} mcp-tab ${item.theme} ${item.width} ${item.sha256} ${item.checkError}\n`,
    );
}
if (results.some((item) => !item.pass)) process.exit(1);
