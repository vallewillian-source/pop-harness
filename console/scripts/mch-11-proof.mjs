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
    process.stderr.write("mch-11-proof: --out <dir> is required\n");
    process.exit(2);
}
const outDir = path.resolve(process.argv[outArg + 1]);
await mkdir(outDir, { recursive: true });

const ORG = "org_1";
const NOW = Date.UTC(2026, 11, 18, 12, 0, 0);
const UI_CONFIG = {
    product_name: "POP Harness",
    logo_url: "",
    login_url: "https://identity.example.com/sign-in",
    plans_url: "",
    return_param: "return_to",
    token_param: "token",
    help: { text: "", url: "" },
    theme: {},
    links: [],
    auth_mode: "external",
    pop_auth: true,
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
const MEMBERS = [
    {
        id: "usr_alice",
        name: "Alice Souza",
        email: "alice@example.com",
        roles: ["owner"],
        status: "active",
        version: "2026-01-01T00:00:00Z",
    },
    {
        id: "usr_bob",
        name: "Bob Lima",
        email: "bob@example.com",
        roles: ["operator"],
        status: "active",
        version: "2026-01-01T00:00:00Z",
    },
    {
        id: "usr_carol",
        name: "Carol Dias",
        email: "carol@example.com",
        roles: ["viewer"],
        status: "active",
        version: "2026-01-01T00:00:00Z",
    },
];
const TEAM = {
    people: [
        { id: "usr_alice", name: "Alice Souza" },
        { id: "usr_bob", name: "Bob Lima" },
        { id: "usr_carol", name: "Carol Dias" },
    ],
};
const DEPARTMENTS = [
    { id: "dep_support", name: "Support", status: "active" },
    { id: "dep_sales", name: "Sales", status: "active" },
];
const MEMBERSHIPS = {
    items: [
        {
            department_id: "dep_support",
            actor_ids: ["user:usr_alice", "user:usr_bob"],
            actors: [
                { actor_id: "user:usr_alice", display_name: "Alice Souza" },
                { actor_id: "user:usr_bob", display_name: "Bob Lima" },
            ],
        },
        {
            department_id: "dep_sales",
            actor_ids: ["user:usr_carol"],
            actors: [{ actor_id: "user:usr_carol", display_name: "Carol Dias" }],
        },
    ],
    next_cursor: null,
};
const ASSISTANT = {
    id: "agent_1",
    org_id: ORG,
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
const INTEGRATIONS = [
    {
        id: "int_alice",
        agent_id: null,
        owner_kind: "member",
        owner_actor_id: "user:usr_alice",
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        has_secret: true,
        configuration: { phone: "5521973900086" },
        secrets_filled: [],
    },
    {
        id: "int_bob_1",
        agent_id: null,
        owner_kind: "member",
        owner_actor_id: "user:usr_bob",
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        has_secret: true,
        configuration: { phone: "5511999990000" },
        secrets_filled: [],
    },
    {
        id: "int_bob_2",
        agent_id: null,
        owner_kind: "member",
        owner_actor_id: "user:usr_bob",
        kind: "whatsapp",
        status: "active",
        connection_state: "disconnected",
        version: 1,
        has_secret: true,
        configuration: { phone: "5511888888888" },
        secrets_filled: [],
    },
    {
        id: "int_carol_none",
        agent_id: null,
        owner_kind: "none",
        owner_actor_id: null,
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        has_secret: true,
        configuration: { phone: "5511777777777", department_id: "dep_support" },
        secrets_filled: [],
    },
    {
        id: "int_agent",
        agent_id: "agent_1",
        owner_kind: "agent",
        owner_actor_id: null,
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        has_secret: true,
        configuration: { phone: "5511666666666" },
        secrets_filled: [],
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
    if (pathname === "/v1/auth/refresh") {
        return {
            status: 200,
            body: {
                access_token: "pophu_proof_token",
                token_type: "Bearer",
                expires_in: 3600,
                user: {
                    id: "usr_alice",
                    email: "alice@example.com",
                    display_name: "Alice Souza",
                    organizations: [
                        { org_id: ORG, name: "Aurora Clinic", roles: ["owner"] },
                    ],
                },
            },
        };
    }
    if (pathname === "/admin/v1/orgs") {
        return { status: 200, body: { items: [ORG_RECORD], next_cursor: null } };
    }
    if (pathname === `/admin/v1/orgs/${ORG}`) {
        return { status: 200, body: ORG_RECORD };
    }
    if (pathname === `/admin/v1/orgs/${ORG}/agents`) {
        return { status: 200, body: { items: [ASSISTANT], next_cursor: null } };
    }
    if (pathname === `/admin/v1/orgs/${ORG}/departments`) {
        return { status: 200, body: { items: DEPARTMENTS, next_cursor: null } };
    }
    if (pathname === `/admin/v1/orgs/${ORG}/members`) {
        return { status: 200, body: MEMBERSHIPS };
    }
    if (pathname === `/admin/v1/orgs/${ORG}/capabilities`) {
        return {
            status: 200,
            body: {
                llm: { configured: false, default_model: "" },
                search: { ready: false },
                handoff: { native_tool: false },
            },
        };
    }
    if (pathname === `/admin/v1/orgs/${ORG}/integrations` && method === "GET") {
        const owner = url.searchParams.get("owner_actor_id");
        const items = INTEGRATIONS.filter(
            (item) => owner === null || item.owner_actor_id === owner,
        );
        return { status: 200, body: { items, next_cursor: null } };
    }
    if (
        pathname.startsWith(`/admin/v1/orgs/${ORG}/integrations/`) &&
        pathname.endsWith("/whatsapp/state")
    ) {
        const id = decodeURIComponent(pathname.split("/")[6] ?? "");
        const item = INTEGRATIONS.find((candidate) => candidate.id === id);
        return {
            status: 200,
            body: {
                state: item?.connection_state === "connected" ? "open" : "closed",
                connection_state: item?.connection_state ?? "disconnected",
                phone:
                    typeof item?.configuration?.["phone"] === "string"
                        ? item.configuration["phone"]
                        : null,
            },
        };
    }
    if (pathname === `/admin/v1/orgs/${ORG}/events`) {
        return {
            status: 404,
            body: { code: "not_found", message: "no event stream in proof" },
        };
    }
    if (pathname === "/v1/directory/members") {
        return {
            status: 200,
            body: {
                organization_id: ORG,
                members: MEMBERS,
                invitations: [],
            },
        };
    }
    if (pathname === "/v1/directory/team") {
        return { status: 200, body: TEAM };
    }
    if (pathname === "/healthz") return { status: 200, body: { status: "ok" } };
    if (pathname === "/metrics") return { status: 200, text: "" };
    if (pathname.includes("/instructions/current")) {
        return { status: 404, body: { code: "not_found", message: "no instructions" } };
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

async function openDialogFor(page, name, title) {
    await page.getByRole("button", { name: `Actions for ${name}` }).click();
    const menu = page.getByRole("menu", { name: `Actions for ${name}` });
    await menu.waitFor({ state: "visible", timeout: 15_000 });
    await menu.getByRole("menuitem", { name: "Channels" }).click();
    const dialog = page.getByRole("dialog", { name: title });
    await dialog.waitFor({ state: "visible", timeout: 15_000 });
    return dialog;
}

const SCENARIOS = [
    {
        id: "team-menu",
        path: `/orgs/${ORG}/usuarios`,
        waitFor: 'section[aria-labelledby="poph-co-users"]',
        before: async (page) => {
            await page.getByRole("button", { name: "Actions for Bob" }).click();
            const menu = page.getByRole("menu", { name: "Actions for Bob" });
            await menu.waitFor({ state: "visible", timeout: 15_000 });
            await page.waitForTimeout(250);
        },
        verify: async (page, viewport) => {
            const rowSelector = viewport.mobile ? "article" : "tr";
            const bob = page.locator(rowSelector, { hasText: "bob@example.com" });
            expectText((await bob.getByTitle("2 channels").count()) === 1, "bob count chip");
            const alice = page.locator(rowSelector, { hasText: "alice@example.com" });
            expectText((await alice.getByTitle("1 channel").count()) === 1, "alice count chip");
            const carol = page.locator(rowSelector, { hasText: "carol@example.com" });
            expectText(
                (await carol.locator(".poph-co-dir-person__channels").count()) === 0,
                "carol has no count chip",
            );
            const menu = page.getByRole("menu", { name: "Actions for Bob" });
            const items = menu.getByRole("menuitem");
            expectText((await items.count()) === 4, "menu has four items");
            const labels = (await items.allTextContents()).map((label) => label.trim());
            expectText(
                JSON.stringify(labels) ===
                    JSON.stringify([
                        "Edit roles and departments",
                        "Channels",
                        "Connect WhatsApp",
                        "Remove",
                    ]),
                `menu labels ${JSON.stringify(labels)}`,
            );
            const icons = await items.evaluateAll((nodes) =>
                nodes.map((node) => node.querySelector("svg") !== null),
            );
            expectText(
                icons.every(Boolean),
                "every menu item has an icon",
            );
            const remove = menu.getByRole("menuitem", { name: "Remove" });
            expectText((await remove.getAttribute("class"))?.includes("danger") === true, "remove danger");
        },
    },
    {
        id: "team-alias",
        path: `/orgs/${ORG}/users`,
        waitFor: 'section[aria-labelledby="poph-co-users"]',
        before: async (page) => {
            await page.waitForTimeout(200);
        },
        verify: async (page) => {
            expectText(
                new URL(page.url()).pathname === `/orgs/${ORG}/usuarios`,
                "users alias redirects to Team",
            );
            expectText(
                (await page.getByText("bob@example.com").count()) === 1,
                "team people are visible",
            );
        },
    },
    {
        id: "dialog-empty",
        path: `/orgs/${ORG}/usuarios`,
        waitFor: 'section[aria-labelledby="poph-co-users"]',
        before: async (page) => {
            const dialog = await openDialogFor(page, "Carol", "Channels of Carol Dias");
            await dialog
                .getByText("No channels of Carol Dias yet")
                .waitFor({ state: "visible", timeout: 15_000 });
            await page.waitForTimeout(250);
        },
        verify: async (page) => {
            const dialog = page.getByRole("dialog", { name: "Channels of Carol Dias" });
            expectText(
                (await dialog.getByRole("button", { name: "Connect WhatsApp" }).count()) === 1,
                "empty state connect action",
            );
            expectText(
                (await dialog
                    .getByText(
                        "Connect a WhatsApp number so Carol Dias's conversations land in Comigo, with no automatic reply.",
                    )
                    .count()) === 1,
                "empty state body",
            );
        },
    },
    {
        id: "dialog-connected",
        path: `/orgs/${ORG}/usuarios`,
        waitFor: 'section[aria-labelledby="poph-co-users"]',
        before: async (page) => {
            const dialog = await openDialogFor(page, "Alice", "Channels of Alice Souza");
            await dialog
                .getByText("+55 (21) 97390-0086")
                .waitFor({ state: "visible", timeout: 15_000 });
            await page.waitForTimeout(250);
        },
        verify: async (page) => {
            const dialog = page.getByRole("dialog", { name: "Channels of Alice Souza" });
            expectText((await dialog.getByText("Connected").count()) >= 1, "state chip");
            expectText(
                (await dialog.getByRole("button", { name: "Manage" }).count()) === 1,
                "manage action",
            );
            expectText(
                (await dialog.getByRole("button", { name: "Change device" }).count()) === 1,
                "change device action",
            );
            expectText(
                (await dialog.getByRole("button", { name: "Disconnect" }).count()) === 1,
                "disconnect action",
            );
            expectText(
                (await dialog.locator("[data-integration-id]").count()) === 1,
                "one owned channel row",
            );
        },
    },
    {
        id: "dialog-manage",
        path: `/orgs/${ORG}/usuarios`,
        waitFor: 'section[aria-labelledby="poph-co-users"]',
        before: async (page) => {
            const dialog = await openDialogFor(page, "Alice", "Channels of Alice Souza");
            await dialog
                .getByText("+55 (21) 97390-0086")
                .waitFor({ state: "visible", timeout: 15_000 });
            await dialog.getByRole("button", { name: "Manage" }).click();
            const drawer = page.getByRole("dialog", {
                name: "Manage WhatsApp · +55 (21) 97390-0086",
            });
            await drawer.waitFor({ state: "visible", timeout: 15_000 });
            await drawer
                .getByRole("option", { name: "Alice Souza" })
                .waitFor({ state: "attached", timeout: 15_000 });
            await page.waitForTimeout(250);
        },
        verify: async (page) => {
            expectText(
                (await page.locator(".poph-ch-member-channels__row").count()) === 1,
                "channel row stays under the drawer",
            );
            const drawer = page.getByRole("dialog", {
                name: "Manage WhatsApp · +55 (21) 97390-0086",
            });
            const select = drawer.getByRole("combobox", { name: "Answered by" });
            expectText(
                (await select.inputValue()) === "member:user:usr_alice",
                "member selected in answered by",
            );
            expectText(
                (await drawer.getByText(/Alice Souza's Comigo/).count()) >= 1,
                "member summary in drawer",
            );
            expectText(
                (await drawer.getByText("Answer messages automatically").count()) === 0,
                "auto answer hidden for member",
            );
        },
    },
];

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
        ({ theme }) => {
            window.localStorage.setItem("poph-console.theme", theme);
            window.localStorage.setItem("poph-console.locale", "en-US");
            window.sessionStorage.clear();
        },
        { theme },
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
        if (answer.body === undefined) {
            return route.fulfill({ status: answer.status, body: "" });
        }
        return jsonResponse(route, answer.body, answer.status);
    });
    await page.goto(`${baseUrl}${scenario.path}`, { waitUntil: "domcontentloaded" });
    await page.locator(scenario.waitFor).first().waitFor({
        state: "visible",
        timeout: 20_000,
    });
    await scenario.before(page, viewport);
    const shotPath = path.join(outDir, `${scenario.id}-${theme}-${viewport.width}.png`);
    const shot = await page.screenshot({ path: shotPath, fullPage: true });
    let checkError = "";
    try {
        await scenario.verify(page, viewport);
    } catch (error) {
        checkError = error instanceof Error ? error.message : String(error);
    }
    const digest = createHash("sha256").update(shot).digest("hex");
    await context.close();
    return {
        scenario: scenario.id,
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
    path.join(outDir, "mch-11-proof.json"),
    `${JSON.stringify(summary, null, 2)}\n`,
);
for (const item of results) {
    process.stdout.write(
        `${item.pass ? "PASS" : "FAIL"} ${item.scenario} ${item.theme} ${item.width} ${item.sha256} ${item.checkError}\n`,
    );
}
if (results.some((item) => !item.pass)) process.exit(1);
