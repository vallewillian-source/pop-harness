import { randomUUID } from "node:crypto";
import type { Page } from "@playwright/test";
import { expect, test, type E2eOrg } from "../fixtures";
import { createAgent, createDepartment, type JsonRecord } from "../harness/seed";
import { ConsoleAssistantPage } from "../pages/console-assistant";

function uniquePart(): string {
    return randomUUID().slice(0, 8);
}

const ENABLED_TOOLS = ["consultar_base", "buscar_produto", "enviar_arquivo", "transferir"];

interface SeededAgent {
    agent: JsonRecord;
    originalDoes: string;
    version: number;
}

async function seedAgent(org: E2eOrg, originalDoes: string): Promise<SeededAgent> {
    const suffix = uniquePart();
    const department = await createDepartment(org.api, org.token, org.id, {
        name: `Bot Support ${suffix}`,
    });
    const agent = await createAgent(org.api, org.token, org.id, {
        name: `Bot Agent ${suffix}`,
        slug: `e2e-bot-${suffix}`,
        departmentId: department.id,
    });
    await org.api.request(
        "POST",
        `/admin/v1/orgs/${org.id}/agents/${agent.id}/instructions`,
        org.token,
        {
            structured: {
                identity: { name: `Bot Agent ${suffix}`, role: "", company: "", company_description: "" },
                principles: [],
                scope: {
                    does: originalDoes,
                    does_not: "",
                    handoff: { department_id: "", reasons: [] },
                },
                flow_steps: [],
                tone: {
                    language: "en",
                    style: "professional",
                    emoji_policy: "moderate",
                    format: "simple_lists",
                    extra_restrictions: "",
                },
                tools: ENABLED_TOOLS.map((name) => ({
                    name,
                    enabled: true,
                    when_to_use: "",
                })),
                extra_instructions: "",
            },
        },
    );
    const current = await currentInstructions(org, agent.id);
    return { agent, originalDoes, version: current.version };
}

type TokenLogin = (page: Page, token: string) => Promise<void>;

async function openPanelOnInstructions(
    page: Page,
    harness: { baseUrl: string; globalToken: string },
    org: E2eOrg,
    tokenLogin: TokenLogin,
    seeded: SeededAgent,
): Promise<ConsoleAssistantPage> {
    await tokenLogin(page, harness.globalToken);
    const assistant = new ConsoleAssistantPage(page, harness.baseUrl);
    await assistant.gotoInstructions(org.id, seeded.agent.id);
    await expect(assistant.greetingField()).toHaveValue(seeded.originalDoes, { timeout: 30_000 });
    await assistant.openPanel();
    await assistant.newConversationButton().click();
    await expect(assistant.emptyState()).toBeVisible({ timeout: 30_000 });
    await expect(assistant.composer()).toBeEnabled({ timeout: 30_000 });
    return assistant;
}

interface AssistantThreadItem {
    id: string;
    title: string;
    version: number;
    updated_at: number;
}

interface TrayItem {
    id: string;
    state: string;
    affordance_id: string | null;
    summary: string;
    diff: string | null;
    applied_at: number | null;
}

async function listThreads(org: E2eOrg): Promise<AssistantThreadItem[]> {
    const page = await org.api.request<{ items: AssistantThreadItem[] }>(
        "GET",
        `/admin/v1/orgs/${org.id}/assistant/threads?limit=50`,
        org.token,
    );
    return page.items;
}

async function threadIds(org: E2eOrg): Promise<Set<string>> {
    const items = await listThreads(org);
    return new Set(items.map((item) => item.id));
}

async function expectNewThread(
    org: E2eOrg,
    before: ReadonlySet<string>,
): Promise<AssistantThreadItem> {
    let found: AssistantThreadItem | undefined;
    await expect
        .poll(
            async () => {
                const items = await listThreads(org);
                found = items.find((item) => !before.has(item.id));
                return found?.id ?? "";
            },
            { timeout: 30_000 },
        )
        .not.toBe("");
    expect(found).toBeDefined();
    return found as AssistantThreadItem;
}

async function renameThread(org: E2eOrg, thread: AssistantThreadItem, title: string): Promise<void> {
    const response = await fetch(
        `${org.api.baseUrl}/admin/v1/orgs/${org.id}/assistant/threads/${thread.id}`,
        {
            method: "PATCH",
            headers: {
                authorization: `Bearer ${org.token}`,
                "content-type": "application/json",
                "if-match": String(thread.version),
            },
            body: JSON.stringify({ title }),
            signal: AbortSignal.timeout(60_000),
        },
    );
    const text = await response.text();
    expect(response.status, text).toBe(200);
}

async function listTray(org: E2eOrg, threadId: string): Promise<TrayItem[]> {
    const page = await org.api.request<{ items: TrayItem[] }>(
        "GET",
        `/admin/v1/orgs/${org.id}/assistant/threads/${threadId}/tray`,
        org.token,
    );
    return page.items;
}

interface CurrentInstructions {
    version: number;
    structured: { scope: { does: string } };
}

async function currentInstructions(org: E2eOrg, agentId: string): Promise<CurrentInstructions> {
    return org.api.request<CurrentInstructions>(
        "GET",
        `/admin/v1/orgs/${org.id}/agents/${agentId}/instructions/current`,
        org.token,
    );
}

test("[BOT-01] BOT_READ renders the screen portrait as markdown and the thread survives in history @smoke", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const suffix = uniquePart();
    const seeded = await seedAgent(org, `Original guidance ${suffix} for every customer.`);
    const assistant = await openPanelOnInstructions(page, harness, org, tokenLogin, seeded);
    await expect(assistant.emptyState()).toBeVisible({ timeout: 30_000 });

    const before = await threadIds(org);
    await assistant.sendMessage("E2E:BOT_READ");

    await expect(assistant.answerHeading("Screen read")).toBeVisible({ timeout: 30_000 });
    await expect(assistant.threadLog().getByText(/@screen agents\.instructions/)).toBeVisible();
    await expect(
        assistant.threadLog().getByText(new RegExp(`agent:${seeded.agent.id}`)),
    ).toBeVisible();
    await expect(assistant.threadLog().getByText("# Screen read", { exact: true })).toHaveCount(0);

    const thread = await expectNewThread(org, before);
    const title = `Bot read thread ${suffix}`;
    await renameThread(org, thread, title);

    await assistant.openToggle().click();
    await expect(assistant.panel()).toHaveCount(0, { timeout: 15_000 });
    await assistant.openPanel();
    await assistant.openHistory();
    await expect(assistant.historyItem(title)).toBeVisible({ timeout: 30_000 });
    await assistant.historyItem(title).click();
    await expect(assistant.composer()).toBeEnabled({ timeout: 30_000 });

    await page.reload();
    await expect(assistant.greetingField()).toBeVisible({ timeout: 30_000 });
    await assistant.openPanel();
    await assistant.openHistory();
    await expect(assistant.historyItem(title)).toBeVisible({ timeout: 30_000 });
    await assistant.historyItem(title).click();
    await expect(assistant.composer()).toBeEnabled({ timeout: 30_000 });
});

test("[BOT-02] BOT_FILL approve applies the tray item and persists the filled guidance @smoke", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const suffix = uniquePart();
    const seeded = await seedAgent(org, `Original guidance ${suffix} for every customer.`);
    const value = `Bot guidance ${suffix} for every customer`;
    const assistant = await openPanelOnInstructions(page, harness, org, tokenLogin, seeded);

    const before = await threadIds(org);
    await assistant.sendMessage(`E2E:BOT_FILL agents.greeting ${value}`);

    await expect(assistant.greetingField()).toHaveValue(value, { timeout: 30_000 });
    await expect(assistant.trayReadyOne()).toBeVisible({ timeout: 30_000 });

    const thread = await expectNewThread(org, before);
    await expect
        .poll(
            async () => {
                const items = await listTray(org, thread.id);
                return items.find((item) => item.state === "pending")?.affordance_id ?? "";
            },
            { timeout: 30_000 },
        )
        .toBe("agents.save");
    const pending = (await listTray(org, thread.id)).find((item) => item.state === "pending");
    expect(pending).toBeDefined();
    expect(pending?.diff ?? "").toContain("agents.greeting");
    expect(pending?.diff ?? "").toContain(value);

    await assistant.approveAllButton().click();
    await expect(assistant.appliedOne()).toBeVisible({ timeout: 30_000 });
    await expect
        .poll(
            async () => {
                const items = await listTray(org, thread.id);
                return items.find((item) => item.id === pending?.id)?.state ?? "";
            },
            { timeout: 30_000 },
        )
        .toBe("applied");

    await assistant.saveButton().click();
    await expect
        .poll(
            async () => {
                const current = await currentInstructions(org, seeded.agent.id);
                return current.structured.scope.does;
            },
            { timeout: 30_000 },
        )
        .toBe(value);
    const saved = await currentInstructions(org, seeded.agent.id);
    expect(saved.version).toBeGreaterThan(seeded.version);
});

test("[BOT-02] BOT_FILL discard reverts the form and drops the tray item without persisting", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const suffix = uniquePart();
    const seeded = await seedAgent(org, `Original guidance ${suffix} for every customer.`);
    const value = `Discarded guidance ${suffix} for every customer`;
    const assistant = await openPanelOnInstructions(page, harness, org, tokenLogin, seeded);

    const before = await threadIds(org);
    await assistant.sendMessage(`E2E:BOT_FILL agents.greeting ${value}`);

    await expect(assistant.greetingField()).toHaveValue(value, { timeout: 30_000 });
    await expect(assistant.trayReadyOne()).toBeVisible({ timeout: 30_000 });

    const thread = await expectNewThread(org, before);
    await expect
        .poll(
            async () => {
                const items = await listTray(org, thread.id);
                return items.filter((item) => item.state === "pending").length;
            },
            { timeout: 30_000 },
        )
        .toBe(1);
    const pending = (await listTray(org, thread.id)).find((item) => item.state === "pending");
    expect(pending).toBeDefined();

    await assistant.discardButton().click();
    await expect(assistant.greetingField()).toHaveValue(seeded.originalDoes, { timeout: 15_000 });
    await expect(assistant.saveButton()).toBeHidden({ timeout: 15_000 });
    await expect(assistant.savedNotice(seeded.version)).toBeVisible({ timeout: 15_000 });

    const removed = await org.api.request<{ removed: boolean }>(
        "DELETE",
        `/admin/v1/orgs/${org.id}/assistant/threads/${thread.id}/tray/${pending?.id}`,
        org.token,
    );
    expect(removed.removed).toBe(true);
    await expect
        .poll(async () => (await listTray(org, thread.id)).length, { timeout: 30_000 })
        .toBe(0);

    const current = await currentInstructions(org, seeded.agent.id);
    expect(current.structured.scope.does).toBe(seeded.originalDoes);
    expect(current.version).toBe(seeded.version);

    const title = `Bot discard thread ${suffix}`;
    await renameThread(org, thread, title);
    await page.reload();
    await expect(assistant.greetingField()).toHaveValue(seeded.originalDoes, { timeout: 30_000 });
    await assistant.openPanel();
    await assistant.openHistory();
    await assistant.historyItem(title).click();
    await expect(assistant.traySection()).toHaveCount(0, { timeout: 30_000 });
});
