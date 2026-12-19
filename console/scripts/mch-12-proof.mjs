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
    process.stderr.write("mch-12-proof: --out <dir> is required\n");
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
const INTEGRATIONS = [
    {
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
    },
    {
        id: "int_assistant",
        agent_id: "agent_1",
        owner_kind: "agent",
        owner_actor_id: null,
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        has_secret: true,
        configuration: { phone: "+5511999999999" },
        secrets_filled: [],
    },
];
const MEMBER_CONVERSATION = {
    id: "conv_member",
    org_id: "org_1",
    agent_id: null,
    integration_id: "int_member",
    channel_owner_actor_id: "user:alice",
    channel: "whatsapp",
    status: "transferred",
    external_peer: "5511988887777",
    client_name: "Carla Mendes",
    agent_name: null,
    summary: null,
    target_department_id: null,
    assignee_id: "user:alice",
    assignee: { id: "user:alice", name: "Alice Souza" },
    owner_type: "human",
    assigned_at: NOW - 7_200_000,
    transferred_at: NOW - 7_200_000,
    version: 2,
    created_at: NOW - 7_200_000,
    updated_at: NOW - 120_000,
    last_message_at: NOW - 120_000,
    last_message: {
        text: "Hi, is the appointment confirmed?",
        at: NOW - 120_000,
        origin: "client",
        author_name: null,
    },
    unread: 1,
    last_read_message_id: null,
    avatar_version: null,
    account_avatar_version: null,
    agent_avatar_version: null,
    agent_avatar_border_color: null,
};
const ASSISTANT_CONVERSATION = {
    id: "conv_assistant",
    org_id: "org_1",
    agent_id: "agent_1",
    integration_id: "int_assistant",
    channel_owner_actor_id: null,
    channel: "whatsapp",
    status: "open",
    external_peer: "5511977776666",
    client_name: "Ana Paula",
    agent_name: "Bia",
    agent: { id: "agent_1", name: "Bia" },
    summary: "Check-up values",
    target_department_id: "dept_reception",
    assignee_id: null,
    owner_type: "agent",
    version: 1,
    created_at: NOW - 5_400_000,
    updated_at: NOW - 300_000,
    last_message_at: NOW - 300_000,
    last_message: {
        text: "Sure, I can help with that.",
        at: NOW - 300_000,
        origin: "agent",
        author_name: "Bia",
    },
    unread: 0,
    last_read_message_id: "msg_prev",
};
const OWNERLESS_CONVERSATION = {
    id: "conv_ownerless",
    org_id: "org_1",
    agent_id: null,
    integration_id: "int_member",
    channel_owner_actor_id: null,
    channel: "whatsapp",
    status: "transferred",
    external_peer: "5511966665555",
    client_name: "Bruno Lima",
    agent_name: null,
    summary: null,
    target_department_id: "dept_reception",
    assignee_id: null,
    owner_type: "queue",
    transferred_at: NOW - 900_000,
    version: 1,
    created_at: NOW - 900_000,
    updated_at: NOW - 900_000,
    last_message_at: NOW - 900_000,
    last_message: {
        text: "Good afternoon, I need help.",
        at: NOW - 900_000,
        origin: "client",
        author_name: null,
    },
    unread: 0,
    last_read_message_id: "msg_prev",
};
const LIST_ITEMS = [MEMBER_CONVERSATION, ASSISTANT_CONVERSATION, OWNERLESS_CONVERSATION];
const LIST_COUNTS = { all: 3, queue: 1, mine: 0, ai: 1, unread: 1, closed: 0 };
const MESSAGES = [
    {
        id: "msg_1",
        org_id: "org_1",
        conversation_id: "conv_member",
        direction: "in",
        role: "user",
        origin: "human",
        author_id: null,
        author_name: null,
        text: "Hi, is the appointment confirmed?",
        attachments: null,
        turn_id: null,
        created_at: NOW - 7_200_000,
    },
    {
        id: "msg_2",
        org_id: "org_1",
        conversation_id: "conv_member",
        direction: "out",
        role: "assistant",
        origin: "human",
        author_id: "user:alice",
        author_name: "Alice Souza",
        text: "Yes, it is confirmed for tomorrow at 9.",
        attachments: null,
        turn_id: null,
        created_at: NOW - 6_600_000,
    },
    {
        id: "msg_3",
        org_id: "org_1",
        conversation_id: "conv_member",
        direction: "in",
        role: "user",
        origin: "human",
        author_id: null,
        author_name: null,
        text: "Perfect, thank you!",
        attachments: null,
        turn_id: null,
        created_at: NOW - 120_000,
    },
];

const SCENARIOS = [
    {
        id: "inbox-list",
        path: "/orgs/org_1/inbox",
        waitFor: ".poph-conv-item__member",
        verify: async (page) => {
            const label = await page.getByText("Alice Souza's WhatsApp").count();
            expectText(label >= 1, "member label in list");
            const via = await page.getByText("via +55 (21) 97390-0086").count();
            expectText(via >= 1, "via number in list");
            const noAssistant = await page.getByText("No assistant").count();
            expectText(noAssistant === 0, "no assistant label absent");
        },
    },
    {
        id: "conversation-member",
        path: "/orgs/org_1/inbox/conv_member",
        waitFor: "h1.poph-conv-head__title",
        verify: async (page) => {
            const heading = await page
                .getByRole("heading", { level: 1, name: "Carla Mendes" })
                .count();
            expectText(heading === 1, "customer heading");
            const labels = await page.getByText("Alice Souza's WhatsApp").count();
            expectText(labels >= 1, "member WhatsApp label");
            const noAssistant = await page.getByText("No assistant").count();
            expectText(noAssistant === 0, "no assistant label absent");
            const handback = await page
                .getByRole("button", { name: "Hand back to AI" })
                .count();
            expectText(handback === 0, "no handback action");
            const via = await page.getByText("WhatsApp · via +55 (21) 97390-0086").count();
            expectText(via >= 1, "via number in details");
            const owner = await page.locator(".poph-inbox-panel__owner-value").allTextContents();
            if (owner.length > 0) {
                expectText(owner[0] === "Alice Souza", "owner row name");
            }
            const avatar = await page.locator(".poph-inbox-panel__owner .sofa-avatar").count();
            expectText(avatar >= 1, "owner row avatar");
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

async function handleApi(route) {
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
    if (pathname === `/admin/v1/orgs/${ORG.id}/departments`) {
        return jsonResponse(route, { items: DEPARTMENTS, next_cursor: null });
    }
    if (pathname === `/admin/v1/orgs/${ORG.id}/members`) return jsonResponse(route, MEMBERS);
    if (pathname === `/admin/v1/orgs/${ORG.id}/integrations` && method === "GET") {
        return jsonResponse(route, { items: INTEGRATIONS, next_cursor: null });
    }
    if (pathname === `/admin/v1/orgs/${ORG.id}/conversations/department-counts`) {
        return jsonResponse(route, { departments: [] });
    }
    if (pathname === `/admin/v1/orgs/${ORG.id}/conversations` && method === "GET") {
        const closed = url.searchParams.get("status") === "closed";
        return jsonResponse(route, {
            items: closed ? [] : LIST_ITEMS,
            counts: closed ? { ...LIST_COUNTS, all: 0, unread: 0 } : LIST_COUNTS,
            next_cursor: null,
        });
    }
    const conversationShow = pathname.match(
        /^\/admin\/v1\/orgs\/[^/]+\/conversations\/([^/]+)$/,
    );
    if (conversationShow !== null && method === "GET") {
        const id = decodeURIComponent(conversationShow[1]);
        const found = LIST_ITEMS.find((item) => item.id === id);
        if (found !== undefined) return jsonResponse(route, found);
        return jsonResponse(route, { code: "not_found", message: "conversation not found" }, 404);
    }
    const conversationMessages = pathname.match(
        /^\/admin\/v1\/orgs\/[^/]+\/conversations\/([^/]+)\/messages$/,
    );
    if (conversationMessages !== null && method === "GET") {
        const id = decodeURIComponent(conversationMessages[1]);
        return jsonResponse(route, {
            items: id === "conv_member" ? MESSAGES : [],
            next_cursor: null,
        });
    }
    const conversationTurns = pathname.match(
        /^\/admin\/v1\/orgs\/[^/]+\/conversations\/([^/]+)\/turns$/,
    );
    if (conversationTurns !== null) {
        return jsonResponse(route, { items: [], next_cursor: null });
    }
    const conversationRead = pathname.match(
        /^\/admin\/v1\/orgs\/[^/]+\/conversations\/([^/]+)\/read$/,
    );
    if (conversationRead !== null && method === "POST") {
        const id = decodeURIComponent(conversationRead[1]);
        return jsonResponse(route, {
            conversation_id: id,
            actor_id: "actor_1",
            last_read_message_id: "msg_3",
            updated_at: NOW,
        });
    }
    const conversationAvatar = pathname.match(
        /^\/admin\/v1\/orgs\/[^/]+\/conversations\/[^/]+\/avatar$/,
    );
    if (conversationAvatar !== null) {
        return jsonResponse(route, { code: "avatar_unavailable", message: "no avatar" }, 404);
    }
    if (pathname.includes("/assistant/threads")) {
        return jsonResponse(route, { items: [], next_cursor: null });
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
            return handleApi(route);
        }
        return route.continue();
    });
    await page.goto(`${baseUrl}${scenario.path}`, { waitUntil: "domcontentloaded" });
    await page.locator(scenario.waitFor).first().waitFor({
        state: "visible",
        timeout: 20_000,
    });
    await page
        .getByText("Alice Souza's WhatsApp")
        .filter({ visible: true })
        .first()
        .waitFor({ state: "visible", timeout: 15_000 });
    await page.waitForTimeout(300);
    let checkError = "";
    try {
        await scenario.verify(page);
    } catch (error) {
        checkError = error instanceof Error ? error.message : String(error);
    }
    if (viewport.mobile) {
        await page.evaluate(() => {
            for (const element of document.querySelectorAll(
                ".poph-inbox-workspace__centre, .poph-inbox-workspace__list",
            )) {
                element.scrollTop = 0;
            }
        });
        await page.waitForTimeout(200);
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
    path.join(outDir, "mch-12-proof.json"),
    `${JSON.stringify(summary, null, 2)}\n`,
);
for (const item of results) {
    process.stdout.write(
        `${item.pass ? "PASS" : "FAIL"} ${item.scenario} ${item.theme} ${item.width} ${item.sha256} ${item.checkError}\n`,
    );
}
if (results.some((item) => !item.pass)) process.exit(1);
