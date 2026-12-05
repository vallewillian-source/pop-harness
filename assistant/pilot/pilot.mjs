import { createRequire } from "node:module";
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "../..");
const require = createRequire(join(root, "console/package.json"));
const { chromium } = require("playwright-core");

const baseUrl = required("PILOT_BASE_URL");
const token = required("PILOT_TOKEN");
const org = required("PILOT_ORG");
const agent = required("PILOT_AGENT");
const conversation = process.env.PILOT_CONVERSATION ?? "";
const scenariosFile = required("PILOT_SCENARIOS");
const resultsFile = required("PILOT_RESULTS");
const jsonFile = required("PILOT_JSON");
const model = process.env.PILOT_MODEL ?? "deepseek-v4.1-flash";
const mode = process.env.ASSISTANT_MODEL ?? "real";

function required(name) {
    const value = process.env[name];
    if (!value) {
        console.error(`missing ${name}`);
        process.exit(2);
    }
    return value;
}

function chromiumPath() {
    if (process.env.PILOT_CHROMIUM) return process.env.PILOT_CHROMIUM;
    const system = "/usr/bin/google-chrome";
    if (existsSync(system)) return system;
    const cache = join(homedir(), ".cache/ms-playwright");
    if (existsSync(cache)) {
        const folders = readdirSync(cache)
            .filter((name) => name.startsWith("chromium-"))
            .sort()
            .reverse();
        for (const folder of folders) {
            for (const candidate of [
                join(cache, folder, "chrome-linux64/chrome"),
                join(cache, folder, "chrome-linux/chrome"),
            ]) {
                if (existsSync(candidate)) return candidate;
            }
        }
    }
    return undefined;
}

function estimateTokens(portrait) {
    if (!portrait) return 0;
    return portrait
        .split("\n")
        .reduce((total, line) => total + Math.ceil(line.length / 4) + 1, 0);
}

function percentile(ordered, fraction) {
    if (ordered.length === 0) return 0;
    const index = Math.min(ordered.length - 1, Math.ceil(fraction * ordered.length) - 1);
    return ordered[Math.max(0, index)];
}

function parseSse(body) {
    const events = [];
    for (const block of body.split(/\r?\n\r?\n/)) {
        let name = "";
        const data = [];
        for (const line of block.split(/\r?\n/)) {
            if (line.startsWith("event:")) name = line.slice(6).trim();
            else if (line.startsWith("data:")) data.push(line.slice(5).trimStart());
        }
        if (name === "" || data.length === 0) continue;
        try {
            events.push({ name, data: JSON.parse(data.join("\n")) });
        } catch {
            events.push({ name, data: data.join("\n") });
        }
    }
    return events;
}

function isFatal(events) {
    const text = events
        .filter((event) => event.name === "error")
        .map((event) => JSON.stringify(event.data))
        .join("\n")
        .toLowerCase();
    return (
        text.includes("429") ||
        text.includes("quota") ||
        text.includes("usage limit") ||
        text.includes("rate limit")
    );
}

async function tray(threadId) {
    if (!threadId) return [];
    const response = await fetch(
        `${baseUrl}/admin/v1/orgs/${org}/assistant/threads/${threadId}/tray`,
        { headers: { authorization: `Bearer ${token}` } },
    );
    if (!response.ok) return [];
    const body = await response.json();
    return body.items ?? [];
}

function includesAny(haystack, needles) {
    if (needles === undefined) return true;
    const lower = haystack.toLowerCase();
    return needles.some((value) => lower.includes(String(value).toLowerCase()));
}

function trayAffordances(items, needles) {
    if (needles === undefined) return true;
    return needles.some((value) =>
        items.some((item) => String(item.affordance_id ?? "") === String(value)),
    );
}

function resourcesContain(resources, needles) {
    if (needles === undefined) return true;
    const text = (resources ?? [])
        .map((resource) =>
            [resource.kind, resource.ref, resource.title, resource.subtitle]
                .filter((part) => part !== undefined && part !== null)
                .join(" "),
        )
        .join("\n");
    return includesAny(text, needles);
}

function stateContains(results, needles) {
    if (needles === undefined) return true;
    const text = (results ?? [])
        .map((result) => String(result.body?.snapshot_diff ?? ""))
        .join("\n");
    return includesAny(text, needles);
}

function matches(success, last, items, pageUrl) {
    const stateHit = stateContains(last.uiResults, success.state_contains);
    const resourceHit = resourcesContain(last.resources, success.resource_contains);
    const affordanceHit = trayAffordances(items, success.tray_affordances);
    const trayMinHit =
        success.tray_min === undefined || items.length >= Number(success.tray_min);
    const noTrayHit =
        success.no_tray === undefined || (success.no_tray ? items.length === 0 : true);
    const routeHit =
        success.route_contains === undefined ||
        String(pageUrl).includes(String(success.route_contains));
    const textHit = includesAny(last.text ?? "", success.text_contains);
    const summaries = items.map((item) => String(item.summary ?? "").toLowerCase());
    const trayHit =
        success.tray_contains === undefined ||
        success.tray_contains.some((value) =>
            summaries.some((summary) => summary.includes(String(value).toLowerCase())),
        );
    return (
        stateHit &&
        resourceHit &&
        affordanceHit &&
        trayMinHit &&
        noTrayHit &&
        routeHit &&
        textHit &&
        trayHit
    );
}

function routeFor(scenario) {
    return scenario.route
        .replaceAll("{org}", org)
        .replaceAll("{agent}", agent)
        .replaceAll("{conversation}", conversation);
}

async function waitForScreen(page, screen) {
    const roots = {
        "agents.instructions": ".poph-sp",
        "agents.knowledge": ".poph-knw",
        channels: ".poph-ch",
        products: ".poph-cat",
        team: ".poph-team",
        company: ".poph-co",
        "inbox.list": ".poph-inbox",
        "inbox.conversation": ".poph-conv",
        help: ".poph-interim",
    };
    const root = roots[screen] ?? ".poph-app__main";
    await page.locator(root).first().waitFor({ state: "visible", timeout: 20_000 });
    if (screen === "agents.knowledge") {
        await page
            .getByText("Delivery deadline")
            .first()
            .waitFor({ state: "visible", timeout: 20_000 })
            .catch(() => undefined);
    }
    if (screen === "inbox.list") {
        await page
            .locator(".poph-inbox-card__name")
            .first()
            .waitFor({ state: "visible", timeout: 20_000 })
            .catch(() => undefined);
    }
    if (screen === "inbox.conversation") {
        await page
            .locator(".poph-conv-composer textarea")
            .first()
            .waitFor({ state: "visible", timeout: 20_000 })
            .catch(() => undefined);
    }
    await page.waitForLoadState("networkidle", { timeout: 15_000 }).catch(() => undefined);
    await page.waitForTimeout(250);
}

async function openPanel(page) {
    const button = page.locator(".poph-navrail__item--button").first();
    await button.waitFor({ state: "visible", timeout: 20_000 });
    const pressed = await button.getAttribute("aria-pressed");
    if (pressed !== "true") await button.click();
    const composer = page.locator(".poph-assistant textarea");
    await composer.waitFor({ state: "visible", timeout: 20_000 });
    await page.waitForFunction(
        () => {
            const field = document.querySelector(".poph-assistant textarea");
            return field !== null && !field.disabled;
        },
        null,
        { timeout: 20_000 },
    );
}

async function startNew(page) {
    const button = page.getByRole("button", { name: "New conversation" });
    if ((await button.count()) === 0) return;
    await button.first().click();
    await page
        .getByText("Start a conversation")
        .waitFor({ state: "visible", timeout: 5_000 })
        .catch(() => undefined);
    await page.waitForTimeout(150);
}

function describeCall(event) {
    const actions = Array.isArray(event.data?.actions) ? event.data.actions : [];
    const read = actions.every((action) => action.type === "read");
    const parts = actions.map((action) => {
        switch (action.type) {
            case "read":
                return action.screen === true ? "screen" : String(action.id ?? "");
            case "fill":
                return `fill:${action.id}`;
            case "select":
                return `select:${action.id}=${action.value}`;
            case "toggle":
                return `toggle:${action.id}=${action.value}`;
            case "click":
                return `click:${action.id}`;
            case "navigate":
                return `navigate:${action.route}`;
            case "focus":
                return `focus:${action.id}`;
            case "highlight":
                return `highlight:${action.id}`;
            case "scroll":
                return `scroll:${action.direction}`;
            case "wait_for":
                return `wait_for:${action.screen}`;
            default:
                return String(action.type ?? "action");
        }
    });
    return `${read ? "ui_read" : "ui_act"}(${parts.join(",")})`;
}

async function sendPrompt(page, prompt) {
    const composer = page.locator(".poph-assistant textarea");
    await composer.fill(prompt);
    const started = Date.now();
    const responsePromise = page.waitForResponse(
        (response) =>
            response.request().method() === "POST" &&
            response.url().includes("/assistant/threads/") &&
            response.url().endsWith("/messages"),
        { timeout: 180_000 },
    );
    await page.locator(".poph-assistant button[type=submit]").click();
    const response = await responsePromise;
    const body = await response.text();
    const latency = Date.now() - started;
    const events = parseSse(body);
    const requestBody = response.request().postDataJSON() ?? {};
    const sent = typeof requestBody.text === "string" ? requestBody.text : "";
    const portrait = sent.includes("\n\n") ? sent.slice(0, sent.indexOf("\n\n")) : "";
    const text = events
        .filter((event) => event.name === "message.text")
        .map((event) => String(event.data.delta ?? ""))
        .join("");
    const start = events.find((event) => event.name === "message.start");
    const end = [...events].reverse().find((event) => event.name === "message.end");
    const error = events.find((event) => event.name === "error");
    const threadId = start?.data?.thread_id ?? null;
    const turnId = start?.data?.turn_id ?? end?.data?.turn_id ?? null;
    return {
        body,
        events,
        text,
        threadId,
        turnId,
        portrait,
        portraitTokens: estimateTokens(portrait),
        inputTokens: Number(end?.data?.tokens?.input ?? 0),
        outputTokens: Number(end?.data?.tokens?.output ?? 0),
        latency,
        state: end?.data?.state ?? "error",
        error: error?.data?.message ?? end?.data?.reason ?? null,
        fatal: isFatal(events),
        resources: Array.isArray(end?.data?.resources) ? end.data.resources : [],
        toolCalls: events
            .filter((event) => event.name === "ui.request")
            .map((event) => describeCall(event)),
    };
}

async function main() {
    const only = (process.env.PILOT_ONLY ?? "")
        .split(",")
        .map((value) => value.trim())
        .filter((value) => value !== "");
    const all = JSON.parse(readFileSync(scenariosFile, "utf8")).scenarios;
    const scenarios = only.length === 0 ? all : all.filter((scenario) => only.includes(scenario.id));
    if (scenarios.length === 0) throw new Error(`unknown scenario: ${only.join(",")}`);
    const browser = await chromium.launch({
        executablePath: chromiumPath(),
        headless: true,
        args: ["--no-sandbox", "--disable-dev-shm-usage"],
    });
    const context = await browser.newContext({
        viewport: { width: 1600, height: 1000 },
        locale: "en-US",
    });
    const page = await context.newPage();
    page.setDefaultTimeout(30_000);

    const uiResults = [];
    page.on("request", (request) => {
        if (request.method() !== "POST") return;
        const url = request.url();
        if (!url.includes("/assistant/turns/") || !url.endsWith("/ui-results")) return;
        let body = null;
        try {
            body = request.postDataJSON();
        } catch {
            body = request.postData();
        }
        uiResults.push({ body, at: Date.now() });
    });

    await page.goto(`${baseUrl}/login`, { waitUntil: "domcontentloaded" });
    await page.getByRole("button", { name: /access token/i }).click();
    await page.locator("#poph-token").fill(token);
    await page.locator("form button[type=submit]").first().click();
    await page.waitForURL(/\/orgs/, { timeout: 30_000 });

    const results = [];
    for (const scenario of scenarios) {
        const route = routeFor(scenario);
        let last = null;
        let outcome = "failed";
        let attempts = 0;
        let portraitTokens = 0;
        let inputTokens = 0;
        let outputTokens = 0;
        let latency = 0;
        let prompt = scenario.goal;
        const toolCalls = [];
        try {
            await page.goto(`${baseUrl}${route}`, { waitUntil: "domcontentloaded" });
            await waitForScreen(page, scenario.screen);
            await openPanel(page);
            await startNew(page);

            for (let attempt = 0; attempt < 2; attempt += 1) {
                attempts = attempt + 1;
                uiResults.length = 0;
                last = await sendPrompt(page, prompt);
                if (portraitTokens === 0) portraitTokens = last.portraitTokens;
                inputTokens += last.inputTokens;
                outputTokens += last.outputTokens;
                latency += last.latency;
                toolCalls.push(...last.toolCalls);
                if (last.fatal) {
                    throw new Error(`model stopped on quota or rate limit: ${last.error ?? last.body.slice(0, 200)}`);
                }
                const items = await tray(last.threadId);
                last.tray = items;
                last.uiResults = [...uiResults];
                if (matches(scenario.success, last, items, page.url())) {
                    outcome = attempt === 0 ? "completed" : "corrected";
                    break;
                }
                prompt = `The previous attempt did not finish. Continue from the current screen and complete this goal, using one small step at a time: ${scenario.goal}`;
            }
        } catch (failure) {
            if (String(failure?.message ?? failure).includes("quota or rate limit")) throw failure;
            last = last ?? {
                text: "",
                portraitTokens: 0,
                inputTokens: 0,
                outputTokens: 0,
                latency: 0,
                state: "error",
                error: String(failure?.message ?? failure),
                tray: [],
                uiResults: [],
                resources: [],
            };
        }

        const note =
            last.error ??
            (last.text ? last.text.replace(/\s+/g, " ").slice(0, 90) : last.state ?? "");
        results.push({
            id: scenario.id,
            screen: scenario.screen,
            bucket: scenario.bucket,
            outcome,
            attempts,
            inputTokens,
            outputTokens,
            portraitTokens,
            latency,
            toolCalls,
            note,
            stateDiffs: (last.uiResults ?? [])
                .map((result) => String(result.body?.snapshot_diff ?? ""))
                .filter((value) => value !== ""),
            trayItems: (last.tray ?? []).map((item) => ({
                id: item.id,
                affordance_id: item.affordance_id,
                state: item.state,
            })),
        });
        console.log(
            `${scenario.id}: ${outcome} in=${inputTokens} out=${outputTokens} portrait=${portraitTokens} ${latency}ms calls=${toolCalls.join(" ")}`,
        );
    }

    await browser.close();

    const completed = results.filter((result) => result.outcome === "completed").length;
    const corrected = results.filter((result) => result.outcome === "corrected").length;
    const failed = results.filter((result) => result.outcome === "failed").length;
    const values = results.map((result) => result.portraitTokens).filter((value) => value > 0);
    const ordered = [...values].sort((left, right) => left - right);
    const median = percentile(ordered, 0.5);
    const p95 = percentile(ordered, 0.95);
    const bucket = (name) => results.filter((result) => result.bucket === name).length;

    const table = [
        "| Scenario | Screen | Bucket | Outcome | Attempts | Input tokens | Output tokens | Portrait tokens | Latency (ms) | Tool calls |",
        "| --- | --- | --- | --- | ---: | ---: | ---: | ---: | ---: | --- |",
        ...results.map(
            (result) =>
                `| ${result.id} | ${result.screen} | ${result.bucket} | ${result.outcome} | ${result.attempts} | ${result.inputTokens} | ${result.outputTokens} | ${result.portraitTokens} | ${result.latency} | ${result.toolCalls.join("<br>")} |`,
        ),
    ].join("\n");

    writeFileSync(
        resultsFile,
        [
            "# Evaluation results",
            "",
            `Model: ${model}`,
            `Mode: ${mode}`,
            `Scenarios: ${results.length}`,
            `Read: ${bucket("read")} · Prepare: ${bucket("prepare")} · Commit: ${bucket("commit")}`,
            "",
            table,
            "",
            `Completed: ${completed}/${results.length}`,
            `Corrected: ${corrected}`,
            `Failed: ${failed}`,
            `Portrait median: ${median} tokens`,
            `Portrait p95: ${p95} tokens`,
            "",
        ].join("\n"),
    );
    writeFileSync(
        jsonFile,
        JSON.stringify(
            {
                model,
                mode,
                completed,
                corrected,
                failed,
                median,
                p95,
                buckets: { read: bucket("read"), prepare: bucket("prepare"), commit: bucket("commit") },
                results,
            },
            null,
            2,
        ),
    );
    console.log(
        `RESULTS ${completed}/${results.length} corrected=${corrected} failed=${failed} median=${median} p95=${p95}`,
    );
}

main().catch((failure) => {
    console.error(failure?.stack ?? failure);
    process.exit(1);
});
