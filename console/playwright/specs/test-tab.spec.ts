import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { expect, test, type E2eOrg } from "../fixtures";
import { t } from "../fixtures/i18n";
import {
    addSnippet,
    createAgent,
    createCategory,
    createDepartment,
    createKnowledgeGroup,
    createOrgToken,
    createProduct,
    linkGroup,
    type JsonRecord,
} from "../harness/seed";
import { TestTabPage } from "../pages/test-tab";

const ASSETS_DIR = join(dirname(fileURLToPath(import.meta.url)), "..", "assets");
const SLOW_TEXT = "Slow reply arriving in spaced chunks for streaming checks.";

function uniquePart(): string {
    return randomUUID().slice(0, 8);
}

const ENABLED_TOOLS = ["consultar_base", "buscar_produto", "enviar_arquivo", "transferir"];

async function seedAgent(org: E2eOrg, options?: { handoff?: boolean }): Promise<JsonRecord> {
    const suffix = uniquePart();
    const department = await createDepartment(org.api, org.token, org.id, {
        name: `Support ${suffix}`,
    });
    const input: Parameters<typeof createAgent>[3] = {
        name: `Test Tab Agent ${suffix}`,
        slug: `e2e-testtab-${suffix}`,
        departmentId: department.id,
    };
    if (options?.handoff === true) {
        const handoffDepartment = await createDepartment(org.api, org.token, org.id, {
            name: `People ${suffix}`,
        });
        input.handoffDepartmentId = handoffDepartment.id;
    }
    const agent = await createAgent(org.api, org.token, org.id, input);
    await org.api.request(
        "POST",
        `/admin/v1/orgs/${org.id}/agents/${agent.id}/instructions`,
        org.token,
        {
            structured: {
                identity: { name: input.name, role: "", company: "", company_description: "" },
                principles: [],
                scope: {
                    does: "",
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
    return agent;
}

function minimalPdfBytes(): Buffer {
    const stream = "BT /F1 24 Tf 72 720 Td (E2E attachment) Tj ET";
    const objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R " +
            "/Resources << /Font << /F1 5 0 R >> >> >>",
        `<< /Length ${stream.length} >>\nstream\n${stream}\nendstream`,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ];
    let pdf = "%PDF-1.4\n";
    const offsets: number[] = [];
    objects.forEach((body, index) => {
        offsets.push(Buffer.byteLength(pdf));
        pdf += `${index + 1} 0 obj\n${body}\nendobj\n`;
    });
    const xrefAt = Buffer.byteLength(pdf);
    pdf += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n`;
    for (const offset of offsets) {
        pdf += `${String(offset).padStart(10, "0")} 00000 n \n`;
    }
    pdf += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xrefAt}\n%%EOF\n`;
    return Buffer.from(pdf, "utf8");
}

type TokenLogin = (page: Page, token: string) => Promise<void>;

async function openTestTab(
    page: Page,
    harness: { baseUrl: string },
    org: E2eOrg,
    tokenLogin: TokenLogin,
    agentId: string,
): Promise<TestTabPage> {
    const created = await createOrgToken(org.api, org.token, org.id, { label: "test-tab" });
    await tokenLogin(page, created.value);
    const testTab = new TestTabPage(page, harness.baseUrl);
    await testTab.goto(org.id, agentId);
    await testTab.newConversation();
    return testTab;
}

type InputFiles = Parameters<ReturnType<TestTabPage["composer"]>["setInputFiles"]>[0];

async function attachFiles(page: Page, files: InputFiles): Promise<void> {
    await page.locator('input[type="file"]').setInputFiles(files);
}

function queuedList(page: Page) {
    return page.getByRole("list", { name: t("testChat.filesToSendLabel") });
}

async function expectPromptToolContains(
    llm: { requests(): Promise<{ messages: Record<string, unknown>[] }[]> },
    needle: string,
): Promise<void> {
    await expect
        .poll(
            async () => {
                const requests = await llm.requests();
                return requests.some((request) =>
                    request.messages.some(
                        (message) =>
                            message.role === "tool" && JSON.stringify(message).includes(needle),
                    ),
                );
            },
            { timeout: 30_000 },
        )
        .toBe(true);
}

async function installGrowthObserver(page: Page): Promise<void> {
    const installed = await page.evaluate((label: string) => {
        const element = document.querySelector(`[aria-label="${label}"]`);
        if (element === null) {
            return false;
        }
        const target = window as unknown as { __e2eSnapshots?: string[] };
        target.__e2eSnapshots = [];
        const record = () => {
            const text = element.textContent ?? "";
            const snapshots = target.__e2eSnapshots ?? [];
            if (snapshots[snapshots.length - 1] !== text) {
                snapshots.push(text);
                target.__e2eSnapshots = snapshots;
            }
        };
        record();
        new MutationObserver(record).observe(element, {
            childList: true,
            characterData: true,
            subtree: true,
        });
        return true;
    }, t("testChat.logLabel"));
    expect(installed).toBe(true);
}

async function growthSnapshots(page: Page): Promise<string[]> {
    return page.evaluate(() => {
        const target = window as unknown as { __e2eSnapshots?: string[] };
        return target.__e2eSnapshots ?? [];
    });
}

test("[TEST-01] sends a plain message and shows the stub reply", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const agent = await seedAgent(org);
    const testTab = await openTestTab(page, harness, org, tokenLogin, agent.id);
    const marker = `test one hello ${uniquePart()}`;
    await testTab.sendMessage(marker);
    await testTab.expectReplyVisible(`Stub reply: ${marker}`);
    await page.reload();
    await testTab.expectReplyVisible(`Stub reply: ${marker}`);
});

test("[TEST-02] streams a slow reply visibly, renders markdown and persists after reload @smoke", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const agent = await seedAgent(org);
    const testTab = await openTestTab(page, harness, org, tokenLogin, agent.id);
    await installGrowthObserver(page);
    await testTab.sendMessage(`E2E:SLOW streaming check ${uniquePart()}`);
    await testTab.expectReplyVisible(SLOW_TEXT);
    const snapshots = (await growthSnapshots(page)).filter((text) => text.includes("Slow reply"));
    expect(snapshots.length).toBeGreaterThanOrEqual(3);
    expect(
        snapshots.some(
            (text) => text.includes("Slow reply arriving") && !text.includes(SLOW_TEXT),
        ),
    ).toBe(true);
    expect(snapshots[snapshots.length - 1]).toContain(SLOW_TEXT);

    await testTab.sendMessage(`E2E:MARKDOWN format check ${uniquePart()}`);
    const log = testTab.logRegion();
    await expect(log.getByRole("heading", { name: "Stub markdown" })).toBeVisible({
        timeout: 30_000,
    });
    await expect(log.getByText("This reply shows")).toBeVisible();
    await expect(log.locator("strong", { hasText: "bold" })).toBeVisible();
    await expect(log.getByRole("link", { name: "the stub docs" })).toBeVisible();
    await expect(log.getByText("alpha", { exact: true })).toBeVisible();

    await page.reload();
    await expect(testTab.logRegion().getByText(SLOW_TEXT)).toBeVisible({ timeout: 30_000 });
    await expect(testTab.logRegion().getByRole("heading", { name: "Stub markdown" })).toBeVisible(
        { timeout: 30_000 },
    );
});

test("[TEST-03] accepts image and PDF attachments and previews the image", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const agent = await seedAgent(org);
    const testTab = await openTestTab(page, harness, org, tokenLogin, agent.id);
    await attachFiles(page, [
        { name: "tiny.png", mimeType: "image/png", buffer: readFileSync(join(ASSETS_DIR, "tiny.png")) },
        { name: "tiny.pdf", mimeType: "application/pdf", buffer: minimalPdfBytes() },
    ]);
    await expect(queuedList(page).getByText("tiny.png")).toBeVisible({ timeout: 15_000 });
    await expect(queuedList(page).getByText("tiny.pdf")).toBeVisible();
    const marker = `test three attachments ${uniquePart()}`;
    await testTab.sendMessage(marker);
    await testTab.expectReplyVisible("Stub reply: A file was sent by the customer");
    const log = testTab.logRegion();
    await expect(log.getByText("tiny.png")).toBeVisible({ timeout: 30_000 });
    await expect(log.getByText("tiny.pdf")).toBeVisible();

    await log
        .getByRole("button", {
            name: t("agentTestTab.viewAttachment", { name: "tiny.png" }),
        })
        .click();
    const dialog = page.getByRole("dialog", {
        name: t("testChat.previewTitle", { name: "tiny.png" }),
    });
    await expect(dialog).toBeVisible({ timeout: 30_000 });
    await expect(
        dialog.getByRole("img", { name: t("testChat.imageFromClient", { name: "tiny.png" }) }),
    ).toBeVisible({ timeout: 30_000 });
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden({ timeout: 15_000 });
});

test("[TEST-03] refuses a wrong-type attachment", async ({ page, harness, org, tokenLogin }) => {
    const agent = await seedAgent(org);
    const testTab = await openTestTab(page, harness, org, tokenLogin, agent.id);
    const name = `notes-${uniquePart()}.txt`;
    await attachFiles(page, [
        { name, mimeType: "text/plain", buffer: Buffer.from("plain text attachment") },
    ]);
    await expect(queuedList(page).getByText(name)).toBeVisible({ timeout: 15_000 });
    const marker = `test three wrong type ${uniquePart()}`;
    await testTab.sendMessage(marker);
    await expect
        .poll(
            async () => {
                const failed =
                    (await page.getByText(t("testChat.turnFailedTitle")).count()) +
                    (await page.getByText(t("agentTestTab.turnErrorTitle")).count());
                return failed > 0;
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    await expect(testTab.logRegion().getByText(`Stub reply: ${marker}`)).toHaveCount(0);
});

test("[TEST-03] refuses an over-limit attachment", async ({ page, harness, org, tokenLogin }) => {
    const agent = await seedAgent(org);
    await openTestTab(page, harness, org, tokenLogin, agent.id);
    const name = `huge-${uniquePart()}.png`;
    await attachFiles(page, [
        { name, mimeType: "image/png", buffer: Buffer.alloc(17 * 1024 * 1024 + 1) },
    ]);
    const alert = page.getByRole("alert").filter({ hasText: name });
    await expect(alert).toBeVisible({ timeout: 15_000 });
    await expect(alert).toContainText("16 MB");
    await expect(queuedList(page).getByText(name)).toHaveCount(0);
});

async function openWhyDrawer(page: Page, testTab: TestTabPage) {
    await testTab
        .logRegion()
        .getByRole("button", { name: t("agentTestTab.why") })
        .last()
        .click();
    const drawer = page.getByRole("dialog", { name: t("agentTestTab.whyTitle") });
    await expect(drawer).toBeVisible({ timeout: 30_000 });
    return drawer;
}

test("[TEST-04] answers E2E:KB from a knowledge snippet with the Why drawer", async ({
    page,
    harness,
    org,
    llm,
    tokenLogin,
}) => {
    const agent = await seedAgent(org);
    const suffix = uniquePart();
    const groupName = `Delivery ${suffix}`;
    const snippetTitle = `Courier delivery ${suffix}`;
    const snippetPhrase = `Orders ${suffix} are delivered by courier after payment confirmation`;
    const group = await createKnowledgeGroup(org.api, org.token, org.id, { name: groupName });
    await addSnippet(org.api, org.token, org.id, group.id, {
        title: snippetTitle,
        content: `${snippetPhrase} ${suffix}.`,
    });
    await linkGroup(org.api, org.token, org.id, agent.id, group.id);
    await org.api.request(
        "POST",
        `/admin/v1/orgs/${org.id}/agents/${agent.id}/knowledge/reindex`,
        org.token,
    );

    const testTab = await openTestTab(page, harness, org, tokenLogin, agent.id);
    await testTab.sendMessage(`E2E:KB courier delivery ${suffix}`);
    await expectPromptToolContains(llm, snippetPhrase);
    await testTab.expectReplyVisible("Based on the tool result", 30_000);
    await expect(testTab.logRegion().getByText(t("agentTestTab.badgeSourcesOne"))).toBeVisible({
        timeout: 30_000,
    });

    const drawer = await openWhyDrawer(page, testTab);
    await expect(
        drawer.getByText(
            t("agentTestTab.summarySources", { sources: t("agentTestTab.sourcesOne") }),
        ),
    ).toBeVisible();
    await expect(drawer.getByText(snippetTitle)).toBeVisible();
    await expect(
        drawer.getByText(t("agentTestTab.groupLine", { group: groupName })),
    ).toBeVisible();
    await expect(
        drawer.getByText(t("agentTestTab.toolLine", { name: "consultar_base" })),
    ).toBeVisible();
    await expect(drawer.getByText(/Answer completed in/)).toBeVisible();
});

test("[TEST-04] answers E2E:PRODUCT from the catalog with the Why drawer", async ({
    page,
    harness,
    org,
    llm,
    tokenLogin,
}) => {
    const agent = await seedAgent(org);
    const suffix = uniquePart();
    const productName = `Aurora Kettle ${suffix}`;
    const category = await createCategory(org.api, org.token, org.id, {
        name: `Widgets ${suffix}`,
    });
    await createProduct(org.api, org.token, org.id, {
        name: productName,
        categoryId: category.id,
        description: `Electric kettle ${suffix} with temperature control`,
        priceText: "42.50",
    });

    const testTab = await openTestTab(page, harness, org, tokenLogin, agent.id);
    await testTab.sendMessage(`E2E:PRODUCT Aurora Kettle ${suffix}`);
    await expectPromptToolContains(llm, productName);
    await testTab.expectReplyVisible("Based on the tool result", 30_000);
    await expect(testTab.logRegion().getByText(t("agentTestTab.badgeCatalog"))).toBeVisible({
        timeout: 30_000,
    });

    const drawer = await openWhyDrawer(page, testTab);
    await expect(
        drawer.getByText(
            t("agentTestTab.summaryProducts", { products: t("agentTestTab.productsOne") }),
        ),
    ).toBeVisible();
    await expect(drawer.getByText(productName)).toBeVisible();
    await expect(drawer.getByText(t("agentTestTab.catalogLine"), { exact: true })).toBeVisible();
    await expect(
        drawer.getByText(t("agentTestTab.toolLine", { name: "buscar_produto" })),
    ).toBeVisible();
    await expect(drawer.getByText(/Answer completed in/)).toBeVisible();
});

test("[TEST-05] sends a library file with preview and download", async ({
    page,
    harness,
    org,
    llm,
    tokenLogin,
}) => {
    const agent = await seedAgent(org);
    const name = `e2e-send-${uniquePart()}.png`;
    const bytes = readFileSync(join(ASSETS_DIR, "tiny.png"));
    const upload = await fetch(
        `${harness.baseUrl}/admin/v1/orgs/${org.id}/agents/${agent.id}/files?filename=${encodeURIComponent(name)}`,
        {
            method: "POST",
            headers: {
                authorization: `Bearer ${org.token}`,
                "content-type": "application/octet-stream",
            },
            body: bytes,
            signal: AbortSignal.timeout(60_000),
        },
    );
    const uploadText = await upload.text();
    expect(upload.status, uploadText).toBe(201);
    const fileId = (JSON.parse(uploadText) as { id: string }).id;
    expect(fileId).not.toBe("");

    const testTab = await openTestTab(page, harness, org, tokenLogin, agent.id);
    await testTab.sendMessage(`E2E:SEND_FILE ${fileId}`);
    await expectPromptToolContains(llm, name);
    const log = testTab.logRegion();
    const attachments = log.getByRole("list", { name: t("agentTestTab.attachmentsLabel") });
    await expect(attachments).toBeVisible({ timeout: 30_000 });
    await expect(attachments.getByText(name)).toBeVisible();

    await log
        .getByRole("button", { name: t("agentTestTab.viewAttachment", { name }) })
        .click();
    const dialog = page.getByRole("dialog", { name: t("testChat.previewTitle", { name }) });
    await expect(dialog).toBeVisible({ timeout: 30_000 });
    await expect(
        dialog.getByRole("img", { name: t("testChat.imageFromAgent", { name }) }),
    ).toBeVisible({ timeout: 30_000 });
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden({ timeout: 15_000 });

    const [download] = await Promise.all([
        page.waitForEvent("download", { timeout: 30_000 }),
        log
            .getByRole("button", {
                name: t("agentTestTab.downloadAttachment", { name }),
            })
            .click(),
    ]);
    expect(download.suggestedFilename()).toBe(name);
});

test("[TEST-06] transfers with E2E:TRANSFER, locks the composer and reopens", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const agent = await seedAgent(org, { handoff: true });
    const testTab = await openTestTab(page, harness, org, tokenLogin, agent.id);
    await testTab.sendMessage(`E2E:TRANSFER customer wants a person ${uniquePart()}`);
    await expect(page.getByText(t("testChat.transferredTitle"))).toBeVisible({
        timeout: 30_000,
    });
    await expect(testTab.composer()).toBeDisabled();
    await expect(
        testTab.conversationList().getByText(t("agentTestTab.badgeTransferred"), { exact: true }),
    ).toBeVisible();

    await page.getByRole("button", { name: t("agentTestTab.reopen"), exact: true }).click();
    await expect(testTab.logRegion().getByText(t("testChat.reopenedTitle"))).toBeVisible({
        timeout: 30_000,
    });
    await expect(testTab.composer()).toBeEnabled();
    const marker = `after reopen ${uniquePart()}`;
    await testTab.sendMessage(marker);
    await expect(testTab.logRegion().getByText(marker)).toBeVisible({ timeout: 30_000 });
    await expect(
        testTab
            .logRegion()
            .getByText("Based on the tool result: Conversation transferred to the human team.")
            .last(),
    ).toBeVisible({ timeout: 30_000 });
    await expect(page.getByText(t("testChat.transferredTitle"))).toBeHidden({ timeout: 30_000 });
});
