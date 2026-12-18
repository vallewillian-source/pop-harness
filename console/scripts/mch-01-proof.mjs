import { createHash } from "node:crypto";
import { createServer } from "node:http";
import { mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const CONSOLE = path.resolve(HERE, "..");
const DIST = path.join(CONSOLE, "dist");
const CHROME = process.env.CHROME_PATH || "/opt/google/chrome/chrome";
const ORG = "org_alpha";
const DAY = 86_400_000;
const NOW = Date.now();

const args = process.argv.slice(2);
function arg(name, fallback) {
    const index = args.indexOf(`--${name}`);
    return index === -1 ? fallback : (args[index + 1] ?? fallback);
}

const OUT = path.resolve(arg("out", path.join(CONSOLE, "mch-01-proof")));

const MIME = {
    ".html": "text/html; charset=utf-8",
    ".js": "text/javascript; charset=utf-8",
    ".mjs": "text/javascript; charset=utf-8",
    ".css": "text/css; charset=utf-8",
    ".json": "application/json; charset=utf-8",
    ".svg": "image/svg+xml",
    ".png": "image/png",
    ".ico": "image/x-icon",
    ".webmanifest": "application/manifest+json",
    ".woff2": "font/woff2",
    ".woff": "font/woff",
    ".ttf": "font/ttf",
};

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
    slug: "clinica-aurora",
    status: "active",
    config: {},
    version: 1,
    created_at: NOW - DAY,
    updated_at: NOW,
};

const MEMBERS = [
    {
        id: "usr_alice",
        name: "Alice",
        email: "alice@example.com",
        roles: ["owner"],
        status: "active",
        version: "2026-01-01T00:00:00Z",
    },
    {
        id: "usr_bob",
        name: "Bob",
        email: "bob@example.com",
        roles: ["operator"],
        status: "active",
        version: "2026-01-01T00:00:00Z",
    },
    {
        id: "usr_carol",
        name: "Carol",
        email: "carol@example.com",
        roles: ["viewer"],
        status: "active",
        version: "2026-01-01T00:00:00Z",
    },
];

const INVITATIONS = [
    {
        id: "inv_dave",
        email: "dave@example.com",
        role: "manager",
        status: "pending",
        delivery: "delivered",
        expires_at: new Date(NOW + 2 * DAY).toISOString(),
        created_at: new Date(NOW).toISOString(),
    },
];

const DEPARTMENTS = [
    { id: "dep_support", name: "Support" },
    { id: "dep_sales", name: "Sales" },
];

const MEMBERSHIPS = {
    items: [
        {
            department_id: "dep_support",
            actor_ids: ["user:usr_alice", "user:usr_bob"],
        },
        { department_id: "dep_sales", actor_ids: ["user:usr_carol"] },
    ],
    next_cursor: null,
};

const AUTH = {
    access_token: "pophu_proof_token",
    token_type: "Bearer",
    expires_in: 3600,
    user: {
        id: "usr_alice",
        email: "alice@example.com",
        display_name: "Alice",
        organizations: [
            { org_id: ORG, name: "Aurora Clinic", roles: ["owner"] },
        ],
    },
};

function apiAnswer(method, pathname) {
    if (pathname === "/admin/v1/ui-config") return { status: 200, body: UI_CONFIG };
    if (pathname === "/v1/auth/refresh") return { status: 200, body: AUTH };
    if (pathname === "/admin/v1/orgs") {
        return { status: 200, body: { items: [ORG_RECORD], next_cursor: null } };
    }
    if (pathname === `/admin/v1/orgs/${ORG}`) return { status: 200, body: ORG_RECORD };
    if (pathname === "/v1/directory/members") {
        return {
            status: 200,
            body: {
                organization_id: ORG,
                members: MEMBERS,
                invitations: INVITATIONS,
            },
        };
    }
    if (pathname === `/admin/v1/orgs/${ORG}/departments`) {
        return { status: 200, body: { items: DEPARTMENTS, next_cursor: null } };
    }
    if (pathname === `/admin/v1/orgs/${ORG}/members`) {
        return { status: 200, body: MEMBERSHIPS };
    }
    if (pathname.endsWith("/events")) return { status: 204, body: null };
    if (pathname === "/healthz") return { status: 200, body: { status: "ok" } };
    if (pathname === "/metrics") return { status: 200, text: "" };
    if (pathname.startsWith("/admin/") || pathname.startsWith("/v1/")) {
        return { status: 200, body: { items: [], next_cursor: null } };
    }
    return null;
}

function serveStatic() {
    const server = createServer((request, response) => {
        const url = new URL(request.url ?? "/", "http://127.0.0.1");
        let relative = decodeURIComponent(url.pathname);
        if (relative === "/") relative = "/index.html";
        let file = path.resolve(DIST, `.${relative}`);
        if (file !== DIST && !file.startsWith(DIST + path.sep)) {
            response.writeHead(403);
            response.end();
            return;
        }
        let isFile = false;
        try {
            isFile = statSync(file).isFile();
        } catch {
            isFile = false;
        }
        if (!isFile) {
            if (path.extname(relative) !== "") {
                response.writeHead(404);
                response.end();
                return;
            }
            file = path.join(DIST, "index.html");
        }
        try {
            const body = readFileSync(file);
            response.writeHead(200, {
                "content-type": MIME[path.extname(file)] ?? "application/octet-stream",
                "cache-control": "no-store",
            });
            response.end(body);
        } catch {
            response.writeHead(404);
            response.end();
        }
    });
    return new Promise((resolve) => {
        server.listen(0, "127.0.0.1", () => resolve(server));
    });
}

async function installRoutes(page) {
    await page.route("**/*", async (route) => {
        const request = route.request();
        const url = new URL(request.url());
        if (url.origin !== BASE_URL) {
            await route.abort();
            return;
        }
        const isApi =
            url.pathname === "/healthz" ||
            url.pathname === "/metrics" ||
            url.pathname.startsWith("/admin/") ||
            url.pathname.startsWith("/v1/") ||
            url.pathname.startsWith("/res/");
        if (!isApi) {
            await route.continue();
            return;
        }
        const answer = apiAnswer(request.method(), url.pathname);
        if (answer === null) {
            await route.fulfill({ status: 404, body: "" });
            return;
        }
        if (answer.text !== undefined) {
            await route.fulfill({
                status: answer.status,
                contentType: "text/plain; charset=utf-8",
                body: answer.text,
            });
            return;
        }
        if (answer.body === null) {
            await route.fulfill({ status: answer.status, body: "" });
            return;
        }
        await route.fulfill({
            status: answer.status,
            contentType: "application/json",
            body: JSON.stringify(answer.body),
        });
    });
}

let BASE_URL = "";

async function capture(browser, theme, width, height, mobile) {
    const context = await browser.newContext({
        viewport: { width, height },
        deviceScaleFactor: 1,
        locale: "en-US",
        timezoneId: "America/Sao_Paulo",
        reducedMotion: "reduce",
        hasTouch: mobile,
        isMobile: mobile,
    });
    await context.addInitScript(
        ({ theme }) => {
            localStorage.setItem("poph-console.theme", theme);
            localStorage.setItem("poph-console.locale", "en-US");
            sessionStorage.clear();
        },
        { theme },
    );
    const page = await context.newPage();
    await installRoutes(page);
    const errors = [];
    page.on("pageerror", (error) => errors.push(error.message));
    await page.goto(`${BASE_URL}/orgs/${ORG}/usuarios`, { waitUntil: "domcontentloaded" });
    await page.waitForSelector('section[aria-labelledby="poph-co-users"]', {
        timeout: 20_000,
    });
    await page.waitForSelector(
        mobile ? ".poph-co-access-cards .poph-co-access-card" : ".poph-co-dir-table tbody tr",
        { timeout: 20_000 },
    );
    const panel = page.locator('section[aria-labelledby="poph-co-users"]');
    const edit = panel.getByRole("button", { name: "Edit" }).first();
    await edit.waitFor({ state: "visible", timeout: 10_000 });
    const editClass = await edit.getAttribute("class");

    const bobTrigger = panel.getByRole("button", { name: "Actions for Bob" });
    await bobTrigger.click();
    const bobMenu = page.getByRole("menu", { name: "Actions for Bob" });
    await bobMenu.waitFor({ state: "visible", timeout: 10_000 });
    await page.waitForTimeout(150);
    const menuItems = bobMenu.getByRole("menuitem");
    const itemCount = await menuItems.count();
    const itemLabels = await menuItems.allTextContents();
    const itemDisabled = await menuItems.evaluateAll((nodes) =>
        nodes.map((node) => node.disabled === true),
    );
    const shotPath = path.join(
        OUT,
        `${theme}-${width}-${mobile ? "mobile-card" : "team-table"}-menu.png`,
    );
    const shot = await page.screenshot({ path: shotPath });
    const shotHash = createHash("sha256").update(shot).digest("hex");

    await page.keyboard.press("Escape");
    await bobMenu.waitFor({ state: "detached", timeout: 10_000 });
    const focusAfterEscape = await page.evaluate(
        () => document.activeElement?.getAttribute("aria-label") ?? "",
    );

    const aliceTrigger = panel.getByRole("button", { name: "Actions for Alice" });
    await aliceTrigger.click();
    const aliceMenu = page.getByRole("menu", { name: "Actions for Alice" });
    await aliceMenu.waitFor({ state: "visible", timeout: 10_000 });
    const aliceRemove = aliceMenu.getByRole("menuitem", { name: /Remove/ });
    const disabledReason = (await aliceRemove.textContent()) ?? "";
    const disabled = await aliceRemove.isDisabled();

    const result = {
        theme,
        view: mobile ? "mobile-card" : "team-table",
        width,
        height,
        screenshot: shotPath,
        sha256: shotHash,
        editClass,
        itemCount,
        itemLabels,
        itemDisabled,
        focusAfterEscape,
        disabledReason,
        disabled,
        pageErrors: errors,
    };
    await context.close();
    return result;
}

async function main() {
    mkdirSync(OUT, { recursive: true });
    const server = await serveStatic();
    try {
        const address = server.address();
        if (address === null || typeof address === "string") {
            throw new Error("static server has no port");
        }
        BASE_URL = `http://127.0.0.1:${address.port}`;
        const browser = await chromium.launch({
            executablePath: CHROME,
            headless: true,
            args: ["--force-device-scale-factor=1"],
        });
        const shots = [];
        try {
            shots.push(await capture(browser, "dark", 1440, 900, false));
            shots.push(await capture(browser, "light", 1440, 900, false));
            shots.push(await capture(browser, "dark", 390, 844, true));
            shots.push(await capture(browser, "light", 390, 844, true));
        } finally {
            await browser.close();
        }
        const failures = [];
        for (const shot of shots) {
            if (shot.pageErrors.length > 0) failures.push(`${shot.theme}-${shot.width}: page errors`);
            if (shot.itemCount !== 2) failures.push(`${shot.theme}-${shot.width}: menu items`);
            if (shot.itemLabels[0] !== "Edit roles and departments") {
                failures.push(`${shot.theme}-${shot.width}: edit label`);
            }
            if (shot.itemLabels[1] !== "Remove" || shot.itemDisabled[1] !== false) {
                failures.push(`${shot.theme}-${shot.width}: remove item`);
            }
            if (shot.focusAfterEscape !== "Actions for Bob") {
                failures.push(`${shot.theme}-${shot.width}: focus return`);
            }
            if (
                shot.disabled !== true ||
                !shot.disabledReason.includes("You cannot change your own roles.")
            ) {
                failures.push(`${shot.theme}-${shot.width}: disabled reason`);
            }
            if (!shot.editClass?.includes("sofa-button--secondary")) {
                failures.push(`${shot.theme}-${shot.width}: edit variant`);
            }
        }
        writeFileSync(
            path.join(OUT, "mch-01-proof.json"),
            `${JSON.stringify(
                {
                    generated_at: new Date().toISOString(),
                    base_url: BASE_URL,
                    shots,
                    failures,
                },
                null,
                2,
            )}\n`,
        );
        for (const shot of shots) {
            process.stdout.write(
                `PASS ${shot.theme} ${shot.width}x${shot.height} ${shot.view} ${shot.sha256}\n`,
            );
        }
        if (failures.length > 0) {
            process.stderr.write(`FAIL ${failures.join("; ")}\n`);
            process.exit(1);
        }
    } finally {
        await new Promise((resolve) => server.close(resolve));
    }
}

main().catch((error) => {
    process.stderr.write(`${error instanceof Error ? error.stack ?? error.message : String(error)}\n`);
    process.exit(1);
});
