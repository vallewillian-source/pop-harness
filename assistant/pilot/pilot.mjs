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

function matches(success, text, items) {
    const lower = text.toLowerCase();
    const summaries = items.map((item) => String(item.summary ?? "").toLowerCase());
    const textHit =
        success.text_contains === undefined ||
        success.text_contains.some((value) => lower.includes(String(value).toLowerCase()));
    const trayHit =
        success.tray_contains === undefined ||
        success.tray_contains.some((value) =>
            summaries.some((summary) => summary.includes(String(value).toLowerCase())),
        );
    return textHit && trayHit;
}

function routeFor(scenario) {
    return scenario.route
        .replaceAll("{org}", org)
        .replaceAll("{agent}", agent)
        .replaceAll("{conversation}", conversation);
}

async function waitForScreen(page, screen) {
    if (screen === "agents.instructions") {
        await page.locator(".poph-sp").waitFor({ state: "visible", timeout: 20_000 });
        return;
    }
    if (screen === "agents.knowledge") {
        await page.locator(".poph-knw").waitFor({ state: "visible", timeout: 20_000 });
        await page.getByText("Delivery deadline").first().waitFor({ state: "visible", timeout: 20_000 });
        return;
    }
    if (screen === "inbox.conversation") {
        await page.locator('textarea[aria-label="Message to the customer"]').waitFor({
            state: "visible",
            timeout: 20_000,
        });
    }
}

async function openPanel(page) {
    const button = page.locator(".poph-navrail__item--button").first();
    await button.waitFor({ state: "visible", timeout: 20_000 });
    const pressed = await button.getAttribute("aria-pressed");
    if (pressed !== "true") await button.click();
    await page.locator(".poph-assistant textarea").waitFor({ state: "visible", timeout: 20_000 });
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
    };
}

async function main() {
    const scenarios = JSON.parse(readFileSync(scenariosFile, "utf8")).scenarios;
    const browser = await chromium.launch({
        executablePath: chromiumPath(),
        headless: true,
        args: ["--no-sandbox", "--disable-dev-shm-usage"],
    });
    const context = await browser.newContext({ viewport: { width: 1600, height: 1000 } });
    const page = await context.newPage();
    page.setDefaultTimeout(30_000);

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
        try {
            await page.goto(`${baseUrl}${route}`, { waitUntil: "domcontentloaded" });
            await waitForScreen(page, scenario.screen);
            await openPanel(page);

            for (let attempt = 0; attempt < 2; attempt += 1) {
                attempts = attempt + 1;
                last = await sendPrompt(page, prompt);
                if (portraitTokens === 0) portraitTokens = last.portraitTokens;
                inputTokens += last.inputTokens;
                outputTokens += last.outputTokens;
                latency += last.latency;
                if (last.fatal) {
                    throw new Error(`model stopped on quota or rate limit: ${last.error ?? last.body.slice(0, 200)}`);
                }
                const items = await tray(last.threadId);
                last.tray = items;
                if (matches(scenario.success, last.text, items)) {
                    outcome = attempt === 0 ? "completed" : "corrected";
                    break;
                }
                prompt = `The previous attempt did not complete. Try again using only the affordances in the portrait, in one batch: ${scenario.goal}`;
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
            };
        }

        const note =
            last.error ??
            (last.text ? last.text.replace(/\s+/g, " ").slice(0, 90) : last.state ?? "");
        results.push({
            id: scenario.id,
            screen: scenario.screen,
            outcome,
            attempts,
            inputTokens,
            outputTokens,
            portraitTokens,
            latency,
            note,
        });
        console.log(
            `${scenario.id}: ${outcome} in=${inputTokens} out=${outputTokens} portrait=${portraitTokens} ${latency}ms`,
        );
    }

    await browser.close();

    const completed = results.filter((result) => result.outcome === "completed").length;
    const transport = results.filter((result) => result.outcome === "corrected").length;
    const values = results.map((result) => result.portraitTokens).filter((value) => value > 0);
    const ordered = [...values].sort((left, right) => left - right);
    const median = ordered.length === 0 ? 0 : ordered[Math.floor((ordered.length - 1) / 2)];

    const table = [
        "| Scenario | Screen | Outcome | Input tokens | Output tokens | Portrait tokens | Latency (ms) |",
        "| --- | --- | --- | ---: | ---: | ---: | ---: |",
        ...results.map(
            (result) =>
                `| ${result.id} | ${result.screen} | ${result.outcome} | ${result.inputTokens} | ${result.outputTokens} | ${result.portraitTokens} | ${result.latency} |`,
        ),
    ].join("\n");

    writeFileSync(
        resultsFile,
        [
            "# Pilot results",
            "",
            `Model: ${model}`,
            `Mode: ${mode}`,
            `Scenarios: ${results.length}`,
            "",
            table,
            "",
            `Completed: ${completed}/${results.length}`,
            `Portrait median: ${median} tokens`,
            "",
        ].join("\n"),
    );
    writeFileSync(
        jsonFile,
        JSON.stringify({ model, mode, completed, corrected: transport, median, results }, null, 2),
    );
    console.log(`RESULTS ${completed}/${results.length} median=${median}`);
}

main().catch((failure) => {
    console.error(failure?.stack ?? failure);
    process.exit(1);
});
