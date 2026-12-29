import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { expect, test, type E2eOrg, uniquePart } from "../fixtures";
import { t } from "../fixtures/i18n";
import { createAgent, type JsonRecord } from "../harness/seed";
import { AgentsConfigPage } from "../pages/agents-config";

const ASSETS_DIR = join(dirname(fileURLToPath(import.meta.url)), "..", "assets");
const PLAIN_PDF_BYTES = readFileSync(join(ASSETS_DIR, "plain-text.pdf"));

async function seedAgent(org: E2eOrg): Promise<JsonRecord> {
    const suffix = uniquePart();
    return createAgent(org.api, org.token, org.id, {
        name: `Documents Agent ${suffix}`,
        slug: `e2e-documents-${suffix}`,
    });
}

type TokenLogin = (page: Page, token: string) => Promise<void>;

async function openFilesTab(
    page: Page,
    harness: { baseUrl: string; globalToken: string },
    orgId: string,
    tokenLogin: TokenLogin,
    agentId: string,
): Promise<AgentsConfigPage> {
    await tokenLogin(page, harness.globalToken);
    const config = new AgentsConfigPage(page, harness.baseUrl);
    await config.goto(orgId, agentId, "files");
    return config;
}

async function uploadPdf(config: AgentsConfigPage, name: string): Promise<void> {
    await config.uploadFileButton().click();
    const dialog = config.uploadFileDialog();
    await expect(dialog).toBeVisible({ timeout: 30_000 });
    await config.libraryFileInput().setInputFiles({
        name,
        mimeType: "application/pdf",
        buffer: PLAIN_PDF_BYTES,
    });
    await expect(dialog.getByText(name).first()).toBeVisible({ timeout: 15_000 });
    await config.librarySendButton().click();
    await expect(config.page.getByText(t("agentFilesTab.uploadedNotice"))).toBeVisible({
        timeout: 30_000,
    });
}

async function findFileId(org: E2eOrg, agentId: string, name: string): Promise<string> {
    let found = "";
    await expect
        .poll(
            async () => {
                const list = await org.api.request<{ items: JsonRecord[] }>(
                    "GET",
                    `/admin/v1/orgs/${org.id}/agents/${agentId}/files`,
                    org.token,
                );
                found =
                    (list.items.find((item) => item.name === name)?.id as string | undefined) ?? "";
                return found;
            },
            { timeout: 30_000 },
        )
        .not.toBe("");
    return found;
}

async function drawField(page: Page, dialog: ReturnType<Page["locator"]>, start: [number, number], end: [number, number]) {
    const layer = dialog.locator(".poph-doc-fields__draw-layer");
    await expect(layer).toBeVisible({ timeout: 30_000 });
    const box = await layer.boundingBox();
    if (box === null) throw new Error("the draw layer has no box");
    await page.mouse.move(box.x + start[0], box.y + start[1]);
    await page.mouse.down();
    await page.mouse.move(box.x + end[0], box.y + end[1], { steps: 6 });
    await page.mouse.up();
}

test("[DOC-VAR-15] creates variable fields, saves, reopens and previews a PDF", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const agent = await seedAgent(org);
    const suffix = uniquePart();
    const name = `proposal-${suffix}.pdf`;
    const config = await openFilesTab(page, harness, org.id, tokenLogin, agent.id);
    await expect(page.getByText(t("agentFilesTab.emptyTitle"))).toBeVisible({ timeout: 30_000 });

    await uploadPdf(config, name);
    const row = config.fileRow(name);
    await expect(row).toBeVisible({ timeout: 30_000 });
    const fileId = await findFileId(org, agent.id, name);

    await page
        .getByRole("button", { name: t("agentFilesTab.documentFieldsLabel", { name }) })
        .click();
    const dialog = page.getByRole("dialog", { name: t("documentFields.title") });
    await expect(dialog).toBeVisible({ timeout: 30_000 });
    await expect(dialog.locator(".poph-pdf-page canvas")).toBeVisible({ timeout: 30_000 });
    await expect(
        dialog.getByText(t("documentFields.emptyInvite")),
    ).toBeVisible({ timeout: 30_000 });

    await dialog.getByRole("button", { name: t("documentFields.text"), exact: true }).click();
    await drawField(page, dialog, [60, 80], [220, 120]);
    const nameInput = dialog.getByLabel(t("documentFields.nameLabel"));
    await expect(nameInput).toHaveValue(t("documentFields.defaultFieldName", { number: 1 }));
    await nameInput.fill("Name");

    await dialog.getByRole("button", { name: t("documentFields.mark"), exact: true }).click();
    await drawField(page, dialog, [80, 200], [110, 230]);
    await expect(nameInput).toBeFocused();
    await nameInput.fill("Accept");
    await expect(dialog.locator(".poph-doc-fields__field")).toHaveCount(2);
    await expect(dialog.getByText(t("documentFields.fieldCount", { count: 2 }))).toBeVisible();

    await dialog.getByRole("button", { name: t("documentFields.save") }).click();
    await expect(page.getByText(t("documentFields.savedToast"))).toBeVisible({ timeout: 30_000 });
    await expect
        .poll(
            async () => {
                const fields = await org.api.request<{
                    fields: Array<{ label: string; type: string }>;
                    version: number;
                }>(
                    "GET",
                    `/admin/v1/orgs/${org.id}/agents/${agent.id}/files/${fileId}/fields`,
                    org.token,
                );
                return fields.fields
                    .map((field) => `${field.label}:${field.type}`)
                    .sort()
                    .join(",");
            },
            { timeout: 30_000 },
        )
        .toBe("Accept:boolean,Name:text");

    await dialog.getByRole("button", { name: t("documentFields.close") }).click();
    await expect(dialog).toBeHidden({ timeout: 15_000 });

    await page
        .getByRole("button", { name: t("agentFilesTab.documentFieldsLabel", { name }) })
        .click();
    const reopened = page.getByRole("dialog", { name: t("documentFields.title") });
    await expect(reopened).toBeVisible({ timeout: 30_000 });
    await expect(reopened.locator(".poph-doc-fields__field")).toHaveCount(2, {
        timeout: 30_000,
    });
    await expect(
        reopened.locator(".poph-doc-fields__list-item", { hasText: "Name" }),
    ).toBeVisible();
    await expect(
        reopened.locator(".poph-doc-fields__list-item", { hasText: "Accept" }),
    ).toBeVisible();

    const previewResponse = page.waitForResponse(
        (response) =>
            response.url().includes(`/files/${fileId}/fields/preview`) &&
            response.request().method() === "POST",
        { timeout: 30_000 },
    );
    await reopened.getByRole("button", { name: t("documentFields.preview") }).click();
    const preview = page.getByRole("dialog", { name: t("agentFilesTab.previewTitle") });
    await expect(preview).toBeVisible({ timeout: 30_000 });
    const firstResponse = await previewResponse;
    expect(firstResponse.status()).toBe(200);
    expect(firstResponse.headers()["content-type"]).toContain("application/pdf");
    const firstBody = firstResponse.request().postDataJSON() as {
        fields: Array<{ label: string }>;
        values: Record<string, unknown>;
    };
    expect(firstBody.fields.map((field) => field.label).sort()).toEqual(["Accept", "Name"]);
    expect(Object.values(firstBody.values)).toContain(true);

    const previewInput = preview.getByLabel("Name");
    await expect(previewInput).toHaveValue("Name");
    await expect(preview.locator(".poph-doc-preview__pages .poph-pdf-page canvas")).toBeVisible({
        timeout: 30_000,
    });

    const secondResponse = page.waitForResponse(
        (response) =>
            response.url().includes(`/files/${fileId}/fields/preview`) &&
            response.request().method() === "POST" &&
            response.status() === 200,
        { timeout: 30_000 },
    );
    await previewInput.fill("Ada Lovelace");
    await secondResponse;
    const secondBody = (await secondResponse).request().postDataJSON() as {
        values: Record<string, unknown>;
    };
    expect(Object.values(secondBody.values)).toContain("Ada Lovelace");
});
