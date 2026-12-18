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
    process.stderr.write("mch-10-proof: --out <dir> is required\n");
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
    updated_at: 1,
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
const PEOPLE = [
    { actorId: "user:alice", name: "Alice Souza" },
    { actorId: "user:bruno", name: "Bruno Lima" },
    { actorId: "user:carla", name: "Carla Dias" },
];
const MEMBERS = {
    items: [
        {
            department_id: "dept_reception",
            actor_ids: PEOPLE.map((person) => person.actorId),
            actors: PEOPLE.map((person) => ({
                actor_id: person.actorId,
                display_name: person.name,
            })),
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
    configuration: { phone: "5511999990000" },
    secrets_filled: [],
};
const HOLDER_INTEGRATION = {
    id: "int_holder",
    agent_id: null,
    owner_kind: "member",
    owner_actor_id: "user:alice",
    kind: "whatsapp",
    status: "active",
    connection_state: "connected",
    version: 1,
    has_secret: true,
    configuration: { phone: "+55 (21) 97390-0086" },
    secrets_filled: [],
};
const NEW_INTEGRATION = {
    id: "int_new",
    agent_id: "agent_1",
    owner_kind: "agent",
    owner_actor_id: null,
    kind: "whatsapp",
    status: "active",
    connection_state: "disconnected",
    version: 1,
    has_secret: true,
    configuration: {},
    secrets_filled: [],
};
const SCENARIOS = [
    {
        id: "step1-member",
        path: "/orgs/org_1/channels/whatsapp/connect?passo=1&owner=user:alice",
        integrations: [],
        states: {},
        waitFor: "Team members",
        verify: async (page) => {
            const summary = page.getByText(
                "Conversations go to Alice Souza's Comigo, with no automatic reply.",
            );
            expectText((await summary.count()) >= 1, "member summary");
            const pressed = await page
                .getByRole("button", { name: /Alice Souza/ })
                .getAttribute("aria-pressed");
            expectText(pressed === "true", "member selected");
            const group = page.getByRole("group", { name: "Team members" });
            expectText((await group.count()) === 1, "team members group");
            const department = await page.locator(".poph-ch-wiz__department").count();
            expectText(department === 0, "department hidden for member");
        },
    },
    {
        id: "step3-member",
        path: "/orgs/org_1/channels/whatsapp/connect?owner=user:alice&integration=int_member&passo=3",
        integrations: [MEMBER_INTEGRATION],
        states: {
            int_member: {
                state: "open",
                connection_state: "connected",
                phone: "5511999990000",
                inbound: "ready",
            },
        },
        waitFor: "Send a real test message",
        verify: async (page) => {
            const banner = page.getByText(
                "The device is connected for Alice Souza: messages go to Alice Souza's Comigo, with no automatic reply.",
            );
            expectText((await banner.count()) >= 1, "member step 3 banner");
            const real = page.getByText(
                "Use another phone and send a message to +55 (11) 99999-0000. It shows up in Alice Souza's Comigo, with no automatic reply.",
            );
            expectText((await real.count()) >= 1, "member real test copy");
            const simulation = await page.getByText("Simulation — not sent to WhatsApp").count();
            expectText(simulation === 0, "no simulation for member");
            const open = await page
                .getByRole("button", { name: "Open Conversations" })
                .count();
            expectText(open === 1, "open conversations action");
            const personRow = page
                .getByText("Person", { exact: true })
                .locator("..");
            expectText(
                ((await personRow.textContent()) ?? "").includes("Alice Souza"),
                "member summary row",
            );
        },
    },
    {
        id: "duplicate-member",
        path: "/orgs/org_1/channels/whatsapp/connect?integration=int_new&passo=2",
        integrations: [HOLDER_INTEGRATION, NEW_INTEGRATION],
        states: {
            int_new: {
                state: "open",
                connection_state: "connected",
                phone: "5521973900086",
                inbound: "ready",
            },
        },
        waitFor: "This number is already in use",
        verify: async (page) => {
            const alert = page.getByRole("alert", { name: "This number is already in use" });
            expectText((await alert.count()) === 1, "duplicate alert");
            const text = (await alert.textContent()) ?? "";
            expectText(
                text.includes(
                    "+55 (21) 97390-0086 is already connected to Alice Souza's WhatsApp. Each number can have only one assistant.",
                ),
                "member holder name in alert",
            );
            expectText(!text.includes("No assistant"), "no assistant label absent");
            const disconnect = await alert
                .getByRole("button", { name: "Disconnect this number" })
                .count();
            expectText(disconnect === 1, "disconnect action");
        },
    },
];

function expectText(condition, label) {
    if (!condition) throw new Error(`check failed: ${label}`);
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
    return new Promise((resolve) => {
        const server = createServer(async (request, response) => {
            const url = new URL(request.url ?? "/", "http://127.0.0.1");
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
            resolve({ server, baseUrl: `http://127.0.0.1:${port}` });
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
    if (pathname === `/admin/v1/orgs/${ORG.id}/agents`) {
        return jsonResponse(route, { items: [ASSISTANT], next_cursor: null });
    }
    if (pathname === `/admin/v1/orgs/${ORG.id}/departments`) {
        return jsonResponse(route, { items: DEPARTMENTS, next_cursor: null });
    }
    if (pathname === `/admin/v1/orgs/${ORG.id}/members`) {
        return jsonResponse(route, MEMBERS);
    }
    const whatsappState = pathname.match(
        /^\/admin\/v1\/orgs\/[^/]+\/integrations\/([^/]+)\/whatsapp\/state$/,
    );
    if (whatsappState !== null) {
        const id = decodeURIComponent(whatsappState[1]);
        const state = scenario.states[id] ?? {
            state: "close",
            connection_state: "disconnected",
        };
        return jsonResponse(route, state);
    }
    const whatsappQr = pathname.match(
        /^\/admin\/v1\/orgs\/[^/]+\/integrations\/([^/]+)\/whatsapp\/qrcode$/,
    );
    if (whatsappQr !== null) {
        return jsonResponse(route, {
            qrcode: { base64: "qr-proof" },
            state: "close",
            connection_state: "awaiting_scan",
        });
    }
    if (pathname === `/admin/v1/orgs/${ORG.id}/integrations` && method === "GET") {
        return jsonResponse(route, {
            items: scenario.integrations,
            next_cursor: null,
        });
    }
    const integrationShow = pathname.match(
        /^\/admin\/v1\/orgs\/[^/]+\/integrations\/([^/]+)$/,
    );
    if (integrationShow !== null && method === "GET") {
        const id = decodeURIComponent(integrationShow[1]);
        const found = scenario.integrations.find((item) => item.id === id);
        if (found !== undefined) return jsonResponse(route, found);
        return jsonResponse(route, { code: "not_found", message: "integration not found" }, 404);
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
    await page.getByText(scenario.waitFor, { exact: false }).first().waitFor({
        state: "visible",
        timeout: 20_000,
    });
    await page.waitForTimeout(250);
    let checkError = "";
    try {
        await scenario.verify(page);
    } catch (error) {
        checkError = error instanceof Error ? error.message : String(error);
    }
    const shotPath = path.join(
        outDir,
        `${scenario.id}-${theme}-${viewport.width}.png`,
    );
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

const { server, baseUrl } = await serveStatic();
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
    server.close();
}
const summary = { generated_at: new Date().toISOString(), base_url: baseUrl, results };
await writeFile(
    path.join(outDir, "mch-10-proof.json"),
    `${JSON.stringify(summary, null, 2)}\n`,
);
for (const item of results) {
    process.stdout.write(
        `${item.pass ? "PASS" : "FAIL"} ${item.scenario} ${item.theme} ${item.width} ${item.sha256} ${item.checkError}\n`,
    );
}
if (results.some((item) => !item.pass)) process.exit(1);
