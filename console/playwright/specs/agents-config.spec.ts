import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { expect, test, type E2eOrg } from "../fixtures";
import { t } from "../fixtures/i18n";
import {
    createAgent,
    createDepartment,
    createKnowledgeGroup,
    createOrg,
    type JsonRecord,
} from "../harness/seed";
import { AgentsConfigPage } from "../pages/agents-config";

const ASSETS_DIR = join(dirname(fileURLToPath(import.meta.url)), "..", "assets");

function uniquePart(): string {
    return randomUUID().slice(0, 8);
}

async function seedAgent(org: E2eOrg): Promise<JsonRecord> {
    const suffix = uniquePart();
    const department = await createDepartment(org.api, org.token, org.id, {
        name: `Config Support ${suffix}`,
    });
    return createAgent(org.api, org.token, org.id, {
        name: `Config Agent ${suffix}`,
        slug: `e2e-cfg-${suffix}`,
        departmentId: department.id,
    });
}

type TokenLogin = (page: Page, token: string) => Promise<void>;

async function openConfig(
    page: Page,
    harness: { baseUrl: string; globalToken: string },
    orgId: string,
    tokenLogin: TokenLogin,
    agentId: string,
    tab: Parameters<AgentsConfigPage["goto"]>[2],
): Promise<AgentsConfigPage> {
    await tokenLogin(page, harness.globalToken);
    const config = new AgentsConfigPage(page, harness.baseUrl);
    await config.goto(orgId, agentId, tab);
    return config;
}

function minimalPdfBytes(): Buffer {
    const stream = "BT /F1 24 Tf 72 720 Td (E2E config guide) Tj ET";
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

async function uploadLibraryFile(
    config: AgentsConfigPage,
    file: { name: string; mimeType: string; buffer: Buffer },
    fields?: { displayName?: string; description?: string },
): Promise<void> {
    await config.uploadFileButton().click();
    const dialog = config.uploadFileDialog();
    await expect(dialog).toBeVisible({ timeout: 30_000 });
    await config.libraryFileInput().setInputFiles(file);
    await expect(dialog.getByText(file.name).first()).toBeVisible({ timeout: 15_000 });
    if (fields?.displayName !== undefined) {
        await dialog.getByLabel(t("agentFilesTab.fieldName")).fill(fields.displayName);
    }
    if (fields?.description !== undefined) {
        await dialog.getByLabel(t("agentFilesTab.fieldDescription")).fill(fields.description);
    }
    await config.librarySendButton().click();
    await expect(pageNotice(config)).toBeVisible({ timeout: 30_000 });
}

function pageNotice(config: AgentsConfigPage) {
    return config.page.getByText(t("agentFilesTab.uploadedNotice"));
}

test("[AGT-06] links a knowledge group, creates a snippet and unlinks the group @smoke", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const agent = await seedAgent(org);
    const suffix = uniquePart();
    const groupName = `Delivery ${suffix}`;
    const group = await createKnowledgeGroup(org.api, org.token, org.id, { name: groupName });
    const config = await openConfig(page, harness, org.id, tokenLogin, agent.id, "knowledge");

    await expect(
        page.getByText(t("agentKnowledgeTab.emptyDetailTitle"), { exact: true }).first(),
    ).toBeVisible({ timeout: 30_000 });

    await config.linkGroupButton().click();
    await expect(config.linkDialog()).toBeVisible({ timeout: 30_000 });
    await config.linkGroupCheckbox(groupName).click();
    await config.linkConfirmButton().click();
    await expect(config.linkDialog()).toBeHidden({ timeout: 30_000 });
    await expect(config.groupButton(groupName)).toBeVisible({ timeout: 30_000 });
    await expect(config.groupButton(groupName)).toHaveAttribute("aria-pressed", "true");
    await expect(config.summaryLine()).toContainText(
        t("agentKnowledgeTab.groupsLinkedOne", { count: 1 }),
    );

    await config.newSnippetButton().click();
    const snippetDialog = config.snippetDialog();
    await expect(snippetDialog).toBeVisible({ timeout: 30_000 });
    const snippetTitle = `Courier note ${suffix}`;
    const snippetContent = `Orders ${suffix} leave by courier after payment.`;
    await snippetDialog.getByLabel(t("agentKnowledgeTab.fieldTitle")).fill(snippetTitle);
    await snippetDialog.getByLabel(t("agentKnowledgeTab.fieldContent")).fill(snippetContent);
    await snippetDialog
        .getByRole("button", { name: t("agentKnowledgeTab.snippetCreate") })
        .click();
    await expect(snippetDialog).toBeHidden({ timeout: 30_000 });
    await expect(page.getByRole("heading", { name: snippetTitle })).toBeVisible({
        timeout: 30_000,
    });
    await expect(page.getByText(snippetContent)).toBeVisible();

    await config.unlinkButton().click();
    const unlinkDialog = config.unlinkDialog();
    await expect(unlinkDialog).toBeVisible({ timeout: 30_000 });
    await unlinkDialog
        .getByRole("button", { name: t("agentKnowledgeTab.unlinkConfirm"), exact: true })
        .click();
    await expect(unlinkDialog).toBeHidden({ timeout: 30_000 });
    await expect(config.groupButton(groupName)).toHaveCount(0, { timeout: 30_000 });
    await expect(
        page.getByText(t("agentKnowledgeTab.emptyDetailTitle"), { exact: true }).first(),
    ).toBeVisible({ timeout: 30_000 });

    await expect
        .poll(
            async () => {
                const fresh = await org.api.request<JsonRecord>(
                    "GET",
                    `/admin/v1/orgs/${org.id}/knowledge/${group.id}`,
                    org.token,
                );
                const agents = Array.isArray(fresh.agents) ? fresh.agents : [];
                return agents.includes(agent.id);
            },
            { timeout: 30_000 },
        )
        .toBe(false);
});

test("[AGT-06] uploads a text file into knowledge and refuses a PDF there", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const agent = await seedAgent(org);
    const suffix = uniquePart();
    const fileBase = `guide-${suffix}`;
    const phrase = `Warranty ${suffix} covers courier damage for two years`;
    const config = await openConfig(page, harness, org.id, tokenLogin, agent.id, "knowledge");
    await expect(
        page.getByText(t("agentKnowledgeTab.emptyDetailTitle"), { exact: true }).first(),
    ).toBeVisible({ timeout: 30_000 });

    await config.openAddMenuItem("agentKnowledgeTab.addUpload");
    const drawer = config.uploadDrawer();
    await expect(drawer).toBeVisible({ timeout: 30_000 });
    await config.uploadFileInput().setInputFiles({
        name: `${fileBase}.txt`,
        mimeType: "text/plain",
        buffer: Buffer.from(`Shipping policy ${suffix}\n${phrase}.`),
    });
    await expect(
        drawer.getByText(t("agentKnowledgeTab.uploadReadyOne", { count: 1 })),
    ).toBeVisible({ timeout: 30_000 });
    await expect(drawer.getByText(t("agentKnowledgeTab.uploadSuccess"))).toBeVisible();
    await config.uploadDoneButton().click();
    await expect(drawer).toBeHidden({ timeout: 30_000 });
    await expect(config.groupButton(fileBase)).toBeVisible({ timeout: 30_000 });
    await expect(page.getByText(phrase)).toBeVisible({ timeout: 30_000 });

    await config.openAddMenuItem("agentKnowledgeTab.addUpload");
    await expect(drawer).toBeVisible({ timeout: 30_000 });
    await config.uploadFileInput().setInputFiles({
        name: `manual-${suffix}.pdf`,
        mimeType: "application/pdf",
        buffer: minimalPdfBytes(),
    });
    await expect(
        drawer.getByText(
            t("agentKnowledgeTab.uploadFailed", {
                reason: t("agentKnowledgeTab.uploadUnsupported"),
            }),
        ),
    ).toBeVisible({ timeout: 30_000 });
    await config.uploadDoneButton().click();
    await expect(drawer).toBeHidden({ timeout: 30_000 });
});

test("[AGT-06] creates a small PDF file through the extractor in the files library", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const agent = await seedAgent(org);
    const suffix = uniquePart();
    const name = `handbook-${suffix}.pdf`;
    const config = await openConfig(page, harness, org.id, tokenLogin, agent.id, "files");
    await expect(page.getByText(t("agentFilesTab.emptyTitle"))).toBeVisible({ timeout: 30_000 });

    await uploadLibraryFile(config, {
        name,
        mimeType: "application/pdf",
        buffer: minimalPdfBytes(),
    });
    await expect(config.fileRow(name)).toBeVisible({ timeout: 30_000 });
    await expect(config.fileRow(name)).toContainText("PDF");

    await expect
        .poll(
            async () => {
                const list = await org.api.request<{ items: JsonRecord[] }>(
                    "GET",
                    `/admin/v1/orgs/${org.id}/agents/${agent.id}/files`,
                    org.token,
                );
                const found = list.items.find((item) => item.name === name);
                return found?.mime;
            },
            { timeout: 30_000 },
        )
        .toBe("application/pdf");
});

test("[AGT-06] site link dialog is unavailable and makes no external request", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const agent = await seedAgent(org);
    const config = await openConfig(page, harness, org.id, tokenLogin, agent.id, "knowledge");
    await expect(
        page.getByText(t("agentKnowledgeTab.emptyDetailTitle"), { exact: true }).first(),
    ).toBeVisible({ timeout: 30_000 });

    const external: string[] = [];
    page.on("request", (request) => {
        const url = new URL(request.url());
        if (url.hostname !== "127.0.0.1" && url.hostname !== "localhost") {
            external.push(url.href);
        }
    });

    await config.openAddMenuItem("agentKnowledgeTab.addSite");
    const dialog = config.siteDialog();
    await expect(dialog).toBeVisible({ timeout: 30_000 });
    await expect(dialog.getByText(t("agentKnowledgeTab.siteUnavailable")).first()).toBeVisible();
    await expect(dialog.getByText(t("agentKnowledgeTab.siteBody"))).toBeVisible();
    await expect(config.siteUrlInput()).toBeDisabled();
    await expect(config.siteImportButton()).toBeDisabled();
    expect(external).toEqual([]);
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden({ timeout: 15_000 });
    expect(external).toEqual([]);
});

test("[AGT-07] enables handoff with a department created inline", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const suffix = uniquePart();
    const freshOrg = await createOrg(org.api, harness.globalToken, {
        name: `E2E config handoff ${suffix}`,
        slug: `e2e-cfg7-${suffix}`,
        externalTenantId: `e2e-cfg7-${suffix}`,
    });
    const agent = await createAgent(org.api, harness.globalToken, freshOrg.id, {
        name: `Handoff Agent ${suffix}`,
        slug: `e2e-cfg7-agent-${suffix}`,
    });
    const config = await openConfig(page, harness, freshOrg.id, tokenLogin, agent.id, "service");

    await expect(page.getByRole("heading", { name: t("agentServiceTab.title") })).toBeVisible({
        timeout: 30_000,
    });
    await expect(config.handoffSwitch()).not.toBeChecked();
    await expect(page.getByText(t("agentServiceTab.handoffOffHint"))).toBeVisible();
    await expect(config.handoffDepartmentSelect()).toBeDisabled();

    await config.handoffSwitch().click();
    await expect(config.handoffSwitch()).toBeChecked();
    await expect(config.handoffDepartmentSelect()).toBeEnabled();
    await config.createDepartmentButton().click();
    const departmentDialog = config.departmentDialog();
    await expect(departmentDialog).toBeVisible({ timeout: 30_000 });
    const departmentName = `People ${suffix}`;
    await departmentDialog
        .getByLabel(t("agentServiceTab.departmentName"))
        .fill(departmentName);
    await departmentDialog
        .getByRole("button", { name: t("agentServiceTab.createDepartment") })
        .click();
    await expect(departmentDialog).toBeHidden({ timeout: 30_000 });
    await expect(
        page.getByText(t("agentServiceTab.departmentCreated", { name: departmentName })),
    ).toBeVisible({ timeout: 30_000 });

    await config.handoffDepartmentSelect().selectOption({ label: departmentName });
    const reason = `Customer asked for a custom quote ${suffix}`;
    await config.reasonInput().fill(reason);
    await config.addReasonButton().click();
    await expect(page.getByText(reason)).toBeVisible({ timeout: 15_000 });

    await config.saveChangesButton().click();
    await expect(page.getByText(/Service saved \(version \d+\)\./)).toBeVisible({
        timeout: 30_000,
    });

    const departmentsBody = await org.api.request<unknown>(
        "GET",
        `/admin/v1/orgs/${freshOrg.id}/departments`,
        harness.globalToken,
    );
    const departments = (
        Array.isArray(departmentsBody)
            ? departmentsBody
            : ((departmentsBody as { items?: unknown }).items ?? [])
    ) as JsonRecord[];
    const department = departments.find((item) => item.name === departmentName);
    expect(department).toBeDefined();

    await expect
        .poll(
            async () => {
                const fresh = await org.api.request<JsonRecord>(
                    "GET",
                    `/admin/v1/orgs/${freshOrg.id}/agents/${agent.id}`,
                    harness.globalToken,
                );
                const situations = (fresh.jev as { handoff_situations?: unknown })?.[
                    "handoff_situations"
                ];
                return {
                    enabled: fresh.human_handoff_enabled,
                    target: fresh.human_handoff_department_id,
                    situations: Array.isArray(situations) ? situations : [],
                };
            },
            { timeout: 30_000 },
        )
        .toMatchObject({
            enabled: true,
            target: department?.id,
            situations: [reason],
        });
});

test("[AGT-08] uploads, previews, downloads and deletes a library file", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const agent = await seedAgent(org);
    const suffix = uniquePart();
    const displayName = `customer-guide-${suffix}.png`;
    const config = await openConfig(page, harness, org.id, tokenLogin, agent.id, "files");
    await expect(page.getByText(t("agentFilesTab.emptyTitle"))).toBeVisible({ timeout: 30_000 });

    await config.uploadFileButton().click();
    const dialog = config.uploadFileDialog();
    await expect(dialog).toBeVisible({ timeout: 30_000 });
    await config.libraryFileInput().setInputFiles({
        name: "tiny.png",
        mimeType: "image/png",
        buffer: readFileSync(join(ASSETS_DIR, "tiny.png")),
    });
    await expect(dialog.getByText(/tiny\.png/)).toBeVisible({ timeout: 15_000 });
    await dialog.getByLabel(t("agentFilesTab.fieldName")).fill(displayName);
    await dialog
        .getByLabel(t("agentFilesTab.fieldDescription"))
        .fill(`Guide shown when delivery ${suffix} is asked about.`);
    await config.librarySendButton().click();
    await expect(pageNotice(config)).toBeVisible({ timeout: 30_000 });
    await expect(config.fileRow(displayName)).toBeVisible({ timeout: 30_000 });
    await expect(config.fileRow(displayName)).toContainText("PNG");
    await expect(
        page.getByText(t("agentFilesTab.footerOne", { count: 1 })),
    ).toBeVisible({ timeout: 15_000 });

    const [download] = await Promise.all([
        page.waitForEvent("download", { timeout: 30_000 }),
        config.fileDownloadButton(displayName).click(),
    ]);
    expect(download.suggestedFilename()).toBe(displayName);

    await config.fileDeleteButton(displayName).click();
    const deleteDialog = config.deleteFileDialog();
    await expect(deleteDialog).toBeVisible({ timeout: 30_000 });
    await deleteDialog
        .getByRole("button", { name: t("agentFilesTab.deleteConfirm") })
        .click();
    await expect(deleteDialog).toBeHidden({ timeout: 30_000 });
    await expect(config.fileRow(displayName)).toHaveCount(0, { timeout: 30_000 });
    await expect(page.getByText(t("agentFilesTab.deletedNotice"))).toBeVisible({
        timeout: 30_000,
    });

    await expect
        .poll(
            async () => {
                const list = await org.api.request<{ items: JsonRecord[] }>(
                    "GET",
                    `/admin/v1/orgs/${org.id}/agents/${agent.id}/files`,
                    org.token,
                );
                return list.items.length;
            },
            { timeout: 30_000 },
        )
        .toBe(0);
});

test("[AGT-09] advanced mode presets, model settings, Jev fields and restore defaults", async ({
    page,
    harness,
    org,
    prefs,
    tokenLogin,
}) => {
    await prefs(page.context(), { mode: "advanced" });
    const suffix = uniquePart();
    const agent = await seedAgent(org);
    const config = await openConfig(page, harness, org.id, tokenLogin, agent.id, "advanced");

    await expect(config.restoreDefaultsButton()).toBeVisible({ timeout: 30_000 });
    await expect(page.getByText(t("agentAdvancedTab.bannerTitle"))).toBeVisible();

    await config.presetButton(t("agentAdvancedTab.presetConservative")).click();
    await expect(config.presetButton(t("agentAdvancedTab.presetConservative"))).toHaveAttribute(
        "aria-pressed",
        "true",
    );
    await expect(config.fieldInput("agentAdvancedTab.fieldTemperature")).toHaveValue("0.1", {
        timeout: 15_000,
    });
    await expect(config.fieldInput("agentAdvancedTab.fieldMaxOutput")).toHaveValue("512");
    await expect(config.fieldInput("agentAdvancedTab.fieldRounds")).toHaveValue("2");

    await config.modelSelect().selectOption({ label: t("agentAdvancedTab.customModel") });
    await expect(config.fieldInput("agentAdvancedTab.fieldProvider")).toBeVisible({
        timeout: 15_000,
    });
    await config.fieldInput("agentAdvancedTab.fieldProvider").fill("openai_compativel");
    const modelText = page.locator("#poph-av-model-name");
    await modelText.fill(`model-${suffix}`);
    await config.fieldInput("agentAdvancedTab.fieldTemperature").fill("0.7");
    await config.fieldInput("agentAdvancedTab.fieldMaxOutput").fill("2048");
    await config.fieldInput("agentAdvancedTab.fieldRounds").fill("3");
    await expect(config.presetButton(t("agentAdvancedTab.presetCustom"))).toHaveAttribute(
        "aria-pressed",
        "true",
    );

    const gate = config.gateButton(t("agentAdvancedTab.gateG3"));
    await gate.click();
    await page
        .getByRole("menuitem", { name: t("agentAdvancedTab.gateOptionOff") })
        .click();
    await expect(gate).toContainText(t("agentAdvancedTab.gateOffHere"), { timeout: 15_000 });

    await config.saveChangesButton().click();
    await expect
        .poll(
            async () => {
                const fresh = await org.api.request<JsonRecord>(
                    "GET",
                    `/admin/v1/orgs/${org.id}/agents/${agent.id}`,
                    org.token,
                );
                const gates = (fresh.jev as { gates?: Record<string, unknown> } | undefined)?.gates;
                return {
                    temperature: fresh.temperature,
                    maxOutput: fresh.max_output_tokens,
                    rounds: fresh.max_tool_rounds,
                    provider: fresh.provider,
                    model: fresh.model,
                    g3: gates?.["g3"],
                };
            },
            { timeout: 30_000 },
        )
        .toMatchObject({
            temperature: 0.7,
            maxOutput: 2048,
            rounds: 3,
            provider: "openai_compativel",
            model: `model-${suffix}`,
            g3: false,
        });

    await config.restoreDefaultsButton().click();
    await expect(page.getByText(t("agentAdvancedTab.restoredDefaults"))).toBeVisible({
        timeout: 15_000,
    });
    await expect(config.fieldInput("agentAdvancedTab.fieldTemperature")).toHaveValue("0.3");
    await expect(config.fieldInput("agentAdvancedTab.fieldMaxOutput")).toHaveValue("1024");
    await expect(gate).toContainText(t("agentAdvancedTab.gateTagInherit"));

    await config.saveChangesButton().click();
    await expect
        .poll(
            async () => {
                const fresh = await org.api.request<JsonRecord>(
                    "GET",
                    `/admin/v1/orgs/${org.id}/agents/${agent.id}`,
                    org.token,
                );
                const gates = (fresh.jev as { gates?: Record<string, unknown> } | undefined)?.gates;
                return {
                    temperature: fresh.temperature,
                    maxOutput: fresh.max_output_tokens,
                    g3: gates?.["g3"],
                    model: fresh.model ?? "",
                };
            },
            { timeout: 30_000 },
        )
        .toMatchObject({ temperature: 0.3, maxOutput: 1024, model: "" });
    const restored = await org.api.request<JsonRecord>(
        "GET",
        `/admin/v1/orgs/${org.id}/agents/${agent.id}`,
        org.token,
    );
    const restoredGates = (restored.jev as { gates?: Record<string, unknown> } | undefined)?.gates;
    expect(restoredGates?.["g3"]).not.toBe(false);
});
