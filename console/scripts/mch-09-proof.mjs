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
    process.stderr.write("mch-09-proof: --out <dir> is required\n");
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
const DEPARTMENTS = [
    {
        id: "dept_reception",
        org_id: "org_1",
        name: "Reception",
        description: "",
        status: "active",
        version: 1,
        created_at: 1,
        updated_at: 1,
    },
];
const ASSISTANT = {
    id: "agent_1",
    org_id: "org_1",
    name: "Example assistant",
    slug: "example-assistant",
    description: "",
    status: "active",
    default_department_id: null,
    human_handoff_department_id: null,
    version: 1,
    created_at: 1,
    updated_at: NOW - 5_400_000,
};
const PEOPLE = [
    { actor_id: "user:alice", display_name: "Alice Souza" },
    { actor_id: "user:bruno", display_name: "Bruno Lima" },
];
const MEMBERS = {
    items: [
        {
            department_id: "dept_reception",
            actor_ids: PEOPLE.map((person) => person.actor_id),
            actors: PEOPLE,
        },
    ],
    next_cursor: null,
};
const MEMBER_INTEGRATION = {
    id: "int_member",
    agent_id: null,
    owner_kind: "member",
    owner_actor_id: "user:alice",
    kind: "whatsapp",
    status: "active",
    connection_state: "connected",
    version: 1,
    has_secret: true,
    configuration: { phone: "5521973900086" },
    secrets_filled: [],
};
const OWNERLESS_INTEGRATION = {
    id: "int_ownerless",
    agent_id: null,
    owner_kind: "none",
    owner_actor_id: null,
    kind: "whatsapp",
    status: "active",
    connection_state: "connected",
    version: 1,
    has_secret: true,
    configuration: { phone: "+5511888888888", department_id: "dept_reception" },
    secrets_filled: [],
};
const ASSISTANT_INTEGRATION = {
    id: "int_assistant",
    agent_id: "agent_1",
    owner_kind: "agent",
    owner_actor_id: null,
    kind: "whatsapp",
    status: "active",
    connection_state: "connected",
    version: 1,
    has_secret: true,
    configuration: { phone: "+5521973900086" },
    secrets_filled: [],
};

const CHANNELS_INTEGRATIONS = [
    MEMBER_INTEGRATION,
    OWNERLESS_INTEGRATION,
    ASSISTANT_INTEGRATION,
];

const SCENARIOS = [
    {
        id: "channels-list",
        path: "/orgs/org_1/channels",
        integrations: CHANNELS_INTEGRATIONS,
        waitFor: ".poph-ch-card__connection",
        verify: async (page) => {
            const member = page.locator('[data-integration-id="int_member"]');
            const ownerless = page.locator('[data-integration-id="int_ownerless"]');
            const assistant = page.locator('[data-integration-id="int_assistant"]');
            expectText((await member.getByText("Alice Souza").count()) >= 1, "member chip name");
            expectText(
                (await member.locator(".poph-ch-member .sofa-avatar").count()) >= 1,
                "member chip avatar",
            );
            expectText((await ownerless.getByText("No owner").count()) >= 1, "no owner chip");
            expectText(
                (await ownerless.getByRole("button", { name: "Choose owner" }).count()) >= 1,
                "choose owner action",
            );
            expectText(
                (await ownerless.getByText("Department: Reception").count()) >= 1,
                "department label",
            );
            expectText(
                (await assistant.getByText(/already connected to Alice Souza's WhatsApp/).count()) >= 1,
                "member holder duplicate warning",
            );
            expectText(
                (await page.getByText("No assistant").count()) === 0,
                "no assistant wording absent",
            );
        },
    },
    {
        id: "drawer-answered-by",
        path: "/orgs/org_1/channels",
        integrations: CHANNELS_INTEGRATIONS,
        waitFor: ".poph-ch-card__connection",
        before: async (page) => {
            await openDrawer(page, "int_member");
            await page.getByRole("combobox", { name: "Answered by" }).waitFor({
                state: "visible",
                timeout: 15_000,
            });
            await page.waitForTimeout(250);
        },
        verify: async (page) => {
            const select = page.getByRole("combobox", { name: "Answered by" });
            expectText(
                (await select.inputValue()) === "member:user:alice",
                "member selected in answered by",
            );
            expectText(
                (await page.getByText(/Alice Souza's Comigo/).count()) >= 1,
                "member summary hint",
            );
            expectText(
                (await page.locator(".poph-ch-drawer__member .sofa-avatar").count()) >= 1,
                "member avatar preview",
            );
            expectText(
                (await page.getByText("Answer messages automatically").count()) === 0,
                "auto answer hidden for member",
            );
            expectText(
                (await page.getByText("Department that receives the conversations").count()) === 0,
                "department hidden for member",
            );
            expectText(
                (await page.getByRole("option", { name: "Alice Souza" }).count()) >= 1,
                "member option present",
            );
            expectText(
                (await page.getByRole("option", { name: "Bruno Lima" }).count()) >= 1,
                "second member option present",
            );
            expectText(
                (await page.getByRole("option", { name: "Example assistant" }).count()) >= 1,
                "assistant option present",
            );
            expectText(
                (await page.getByRole("option", { name: "No assistant" }).count()) >= 1,
                "no assistant option present",
            );
        },
    },
    {
        id: "drawer-confirm",
        path: "/orgs/org_1/channels",
        integrations: CHANNELS_INTEGRATIONS,
        waitFor: ".poph-ch-card__connection",
        before: async (page) => {
            await openDrawer(page, "int_assistant");
            const select = page.getByRole("combobox", { name: "Answered by" });
            await select.waitFor({ state: "visible", timeout: 15_000 });
            await page.getByRole("option", { name: "Bruno Lima" }).waitFor({
                state: "attached",
                timeout: 15_000,
            });
            await select.selectOption("member:user:bruno");
            await page.getByRole("button", { name: "Save changes" }).click();
            await page.getByRole("dialog", { name: "Change who answers this number?" }).waitFor({
                state: "visible",
                timeout: 15_000,
            });
            await page.waitForTimeout(250);
        },
        verify: async (page) => {
            const dialog = page.getByRole("dialog", { name: "Change who answers this number?" });
            expectText(
                (await dialog
                    .getByText(
                        "Open conversations on this number move to Bruno Lima's Comigo, with no automatic reply.",
                    )
                    .count()) >= 1,
                "confirmation describes member effect",
            );
            expectText(
                (await dialog.getByRole("button", { name: "Confirm change" }).count()) >= 1,
                "confirmation action present",
            );
        },
    },
    {
        id: "home-activity",
        path: "/orgs/org_1/inicio",
        integrations: [MEMBER_INTEGRATION],
        waitFor: ".poph-hm-activity",
        verify: async (page) => {
            const panel = page.locator(".poph-hm-activity");
            expectText(
                (await panel.getByText("WhatsApp connected").count()) >= 1,
                "channel activity row",
            );
            expectText(
                (await panel.getByText("+55 (21) 97390-0086 · Alice Souza").count()) >= 1,
                "member name in activity",
            );
            const avatar = panel.locator(".poph-hm-activity__icon .sofa-avatar");
            expectText((await avatar.count()) >= 1, "member avatar in activity");
            const style = (await avatar.first().getAttribute("style")) ?? "";
            expectText(style.includes("--pop-identity-members"), "member avatar identity");
            expectText(
                (await panel.getByText(/No assistant/).count()) === 0,
                "no assistant wording absent in activity",
            );
        },
    },
];

function expectText(condition, label) {
    if (!condition) throw new Error(`check failed: ${label}`);
}

async function openDrawer(page, id) {
    const row = page.locator(`[data-integration-id="${id}"]`);
    const manage = row.getByRole("button", { name: "Manage" });
    if ((await manage.count()) > 0) {
        await manage.first().click();
        return;
    }
    await row.getByRole("button", { name: /actions/i }).click();
    await page.getByRole("menuitem", { name: "Manage" }).click();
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

function jsonResponse(route, body, status = 200) {
    return route.fulfill({
        status,
        contentType: "application/json",
        body: JSON.stringify(body),
    });
}

function serveStatic() {
    const streams = new Set();
    return new Promise((resolve) => {
        const server = createServer(async (request, response) => {
            const url = new URL(request.url ?? "/", "http://127.0.0.1");
            if (url.pathname.endsWith("/events")) {
                response.writeHead(200, {
                    "content-type": "text/event-stream",
                    "cache-control": "no-store",
                    connection: "keep-alive",
                });
                response.write(": connected\n\n");
                streams.add(response);
                request.on("close", () => streams.delete(response));
                return;
            }
            const relative =
                decodeURIComponent(url.pathname) === "/" ? "/index.html" : url.pathname;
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
            resolve({
                server,
                baseUrl: `http://127.0.0.1:${port}`,
                closeStreams: () => {
                    for (const response of streams) response.end();
                    streams.clear();
                },
            });
        });
    });
}

async function handleApi(route, scenario) {
    const url = new URL(route.request().url());
    const pathname = url.pathname;
    const method = route.request().method();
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
    if (pathname === "/healthz") return jsonResponse(route, { status: "ok" });
    if (pathname === "/metrics") {
        return route.fulfill({ status: 200, contentType: "text/plain", body: "" });
    }
    if (pathname === "/admin/v1/orgs") {
        return jsonResponse(route, { items: [ORG], next_cursor: null });
    }
    if (pathname === `/admin/v1/orgs/${ORG.id}`) return jsonResponse(route, ORG);
    if (pathname === `/admin/v1/orgs/${ORG.id}/agents`) {
        return jsonResponse(route, { items: [ASSISTANT], next_cursor: null });
    }
    if (pathname === `/admin/v1/orgs/${ORG.id}/departments`) {
        return jsonResponse(route, { items: DEPARTMENTS, next_cursor: null });
    }
    if (pathname === `/admin/v1/orgs/${ORG.id}/members`) {
        return jsonResponse(route, MEMBERS);
    }
    if (pathname === `/admin/v1/orgs/${ORG.id}/capabilities`) {
        return jsonResponse(route, {
            llm: { configured: false, default_model: "" },
            search: { ready: false },
            handoff: { native_tool: false },
        });
    }
    if (pathname.endsWith("/instructions/current")) {
        return jsonResponse(route, { code: "not_found", message: "no instructions" }, 404);
    }
    if (pathname === `/admin/v1/orgs/${ORG.id}/integrations` && method === "GET") {
        return jsonResponse(route, {
            items: scenario.integrations,
            next_cursor: null,
        });
    }
    if (pathname === `/admin/v1/orgs/${ORG.id}/matrix/spaces`) {
        return jsonResponse(route, { items: [] });
    }
    if (pathname === `/admin/v1/orgs/${ORG.id}/matrix`) {
        return jsonResponse(route, {
            enabled: false,
            connected: false,
            pending_failures: 0,
            updated_at: 1,
        });
    }
    if (pathname.startsWith("/admin/") || pathname.startsWith("/v1/")) {
        return jsonResponse(route, { items: [], next_cursor: null });
    }
    return jsonResponse(route, {});
}

async function capture(browser, baseUrl, scenario, theme, viewport) {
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
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    await page.route("**/*", (route) => {
        const url = new URL(route.request().url());
        if (url.origin !== baseUrl) return route.continue();
        if (url.pathname.endsWith("/events")) return route.continue();
        if (
            url.pathname.startsWith("/admin/") ||
            url.pathname.startsWith("/v1/") ||
            url.pathname === "/healthz" ||
            url.pathname === "/metrics"
        ) {
            return handleApi(route, scenario);
        }
        return route.continue();
    });
    await page.goto(`${baseUrl}${scenario.path}`, { waitUntil: "domcontentloaded" });
    await page.locator(scenario.waitFor).first().waitFor({
        state: "visible",
        timeout: 20_000,
    });
    if (scenario.before !== undefined) await scenario.before(page);
    await page.waitForTimeout(300);
    let checkError = "";
    try {
        await scenario.verify(page);
    } catch (error) {
        checkError = error instanceof Error ? error.message : String(error);
    }
    const shotPath = path.join(outDir, `${scenario.id}-${theme}-${viewport.width}.png`);
    const shot = await page.screenshot({ path: shotPath, fullPage: true });
    const digest = createHash("sha256").update(shot).digest("hex");
    await context.close();
    return {
        scenario: scenario.id,
        theme,
        width: viewport.width,
        height: viewport.height,
        screenshot: shotPath,
        sha256: digest,
        errors,
        checkError,
        pass: checkError === "" && errors.length === 0,
    };
}

const { server, baseUrl, closeStreams } = await serveStatic();
const browser = await chromium.launch({
    executablePath: CHROME,
    headless: true,
    args: ["--no-sandbox", "--disable-gpu", "--force-device-scale-factor=1"],
});
const results = [];
try {
    for (const scenario of SCENARIOS) {
        for (const theme of ["dark", "light"]) {
            for (const viewport of [
                { width: 1440, height: 900, mobile: false },
                { width: 390, height: 844, mobile: true },
            ]) {
                results.push(await capture(browser, baseUrl, scenario, theme, viewport));
            }
        }
    }
} finally {
    await browser.close();
    closeStreams();
    server.close();
}
const summary = { generated_at: new Date().toISOString(), base_url: baseUrl, results };
await writeFile(
    path.join(outDir, "mch-09-proof.json"),
    `${JSON.stringify(summary, null, 2)}\n`,
);
for (const item of results) {
    process.stdout.write(
        `${item.pass ? "PASS" : "FAIL"} ${item.scenario} ${item.theme} ${item.width} ${item.sha256} ${item.checkError}\n`,
    );
}
if (results.some((item) => !item.pass)) process.exit(1);
