import { readFileSync, rmSync, writeFileSync } from "node:fs";
import { randomUUID } from "node:crypto";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test, type E2eHarness } from "../fixtures";
import { t } from "../fixtures/i18n";
import type { ApiClient } from "../harness/api";
import {
    createAgent,
    createDepartment,
    createOrg,
    createOrgToken,
    type JsonRecord,
} from "../harness/seed";
import { TokenLoginPage } from "../pages/auth";
import {
    CompaniesPage,
    CompanyAccessPage,
    CompanyAiPage,
    CompanyBackupPage,
    CompanyDataPage,
} from "../pages/company";

function uniquePart(): string {
    return randomUUID().slice(0, 8);
}

interface FreshOrg {
    id: string;
    name: string;
    slug: string;
}

async function freshOrg(api: ApiClient, harness: E2eHarness, label: string): Promise<FreshOrg> {
    const suffix = uniquePart();
    const slug = `e2e-${label}-${suffix}`;
    const created = await createOrg(api, harness.globalToken, {
        name: `E2E ${label} org ${suffix}`,
        slug,
        externalTenantId: slug,
    });
    return { id: created.id, name: created.name ?? `E2E ${label} org ${suffix}`, slug };
}

async function seedAgent(
    api: ApiClient,
    token: string,
    orgId: string,
    input: { name: string; model?: string; provider?: string },
): Promise<JsonRecord> {
    const suffix = uniquePart();
    const department = await createDepartment(api, token, orgId, {
        name: `Company Dept ${suffix}`,
    });
    return createAgent(api, token, orgId, {
        name: input.name,
        slug: `e2e-company-agent-${suffix}`,
        departmentId: department.id,
        model: input.model,
        provider: input.provider,
    });
}

interface OrgRecord {
    id: string;
    name: string;
    status: string;
    version: number;
    config?: Record<string, unknown> | null;
    [key: string]: unknown;
}

async function getOrg(api: ApiClient, token: string, orgId: string): Promise<OrgRecord> {
    return api.request<OrgRecord>("GET", `/admin/v1/orgs/${orgId}`, token);
}

async function setOrgStatus(
    harness: E2eHarness,
    orgId: string,
    status: string,
): Promise<void> {
    const current = await harnessGetOrg(harness, orgId);
    const response = await fetch(`${harness.baseUrl}/admin/v1/orgs/${orgId}`, {
        method: "PATCH",
        headers: {
            authorization: `Bearer ${harness.globalToken}`,
            "content-type": "application/json",
            "if-match": String(current.version),
        },
        body: JSON.stringify({ status }),
        signal: AbortSignal.timeout(60_000),
    });
    const text = await response.text();
    expect(response.status, text).toBe(200);
}

async function harnessGetOrg(harness: E2eHarness, orgId: string): Promise<OrgRecord> {
    const response = await fetch(`${harness.baseUrl}/admin/v1/orgs/${orgId}`, {
        headers: { authorization: `Bearer ${harness.globalToken}` },
        signal: AbortSignal.timeout(60_000),
    });
    const text = await response.text();
    expect(response.status, text).toBe(200);
    return JSON.parse(text) as OrgRecord;
}

test("[ORG-01] company data edits save, a stale context hits the version conflict, archive reactivates and deletion without force is refused", async ({
    browser,
    api,
    harness,
    tokenLogin,
}) => {
    const org = await freshOrg(api, harness, "org01");
    await seedAgent(api, harness.globalToken, org.id, {
        name: `Org01 Agent ${uniquePart()}`,
    });
    const contextA = await browser.newContext();
    const contextB = await browser.newContext();
    const pageA = await contextA.newPage();
    const pageB = await contextB.newPage();
    try {
        await tokenLogin(pageA, harness.globalToken);
        await tokenLogin(pageB, harness.globalToken);
        const dataA = new CompanyDataPage(pageA, harness.baseUrl);
        const dataB = new CompanyDataPage(pageB, harness.baseUrl);
        await dataA.gotoData(org.id);
        await dataA.expectLoaded();
        await dataB.gotoData(org.id);
        await dataB.expectLoaded();

        const nameA = `E2E org01 renamed ${uniquePart()}`;
        const description = `Org01 description ${uniquePart()}`;
        await dataA.nameInput().fill(nameA);
        await dataA.descriptionInput().fill(description);
        await dataA.retentionSelect().selectOption("30");
        await dataA.save();
        const afterA = await getOrg(api, harness.globalToken, org.id);
        expect(afterA.name).toBe(nameA);
        expect(afterA.config?.["description"]).toBe(description);
        expect(afterA.config?.["retention_days"]).toBe(30);

        const nameB = `E2E org01 stale ${uniquePart()}`;
        await dataB.nameInput().fill(nameB);
        await expect(dataB.saveButton()).toBeEnabled({ timeout: 15_000 });
        await dataB.saveButton().click();
        await expect(dataB.conflictTitle()).toBeVisible({ timeout: 30_000 });
        await expect(dataB.conflictBody()).toBeVisible({ timeout: 15_000 });
        await expect(dataB.nameInput()).toHaveValue(nameB);
        await dataB.reloadButton().click();
        await expect(dataB.conflictTitle()).toBeHidden({ timeout: 15_000 });
        await dataB.save();
        const afterB = await getOrg(api, harness.globalToken, org.id);
        expect(afterB.name).toBe(nameB);

        await dataA.gotoData(org.id);
        await dataA.expectLoaded();
        await dataA.archive();
        expect((await getOrg(api, harness.globalToken, org.id)).status).toBe("archived");
        await dataA.reactivateButton().click();
        await expect(dataA.unarchivedNotice()).toBeVisible({ timeout: 30_000 });
        expect((await getOrg(api, harness.globalToken, org.id)).status).toBe("active");

        await dataA.deleteButton().click();
        await expect(dataA.deleteDialog()).toBeVisible({ timeout: 15_000 });
        await expect(dataA.deleteConfirmButton()).toBeDisabled();
        await dataA.deleteTypeInput(nameB).fill(nameB);
        await expect(dataA.deleteConfirmButton()).toBeEnabled({ timeout: 15_000 });
        await dataA.deleteConfirmButton().click();
        await expect(dataA.deleteRefusedTitle()).toBeVisible({ timeout: 30_000 });
        await expect(dataA.deleteForceCheckbox()).toBeVisible({ timeout: 15_000 });
        await dataA.deleteCancelButton().click();
        await expect(dataA.deleteDialog()).toBeHidden({ timeout: 15_000 });
        expect((await getOrg(api, harness.globalToken, org.id)).name).toBe(nameB);
    } finally {
        await contextA.close().catch(() => undefined);
        await contextB.close().catch(() => undefined);
    }
});

test("[ORG-02] ai models tab lists models with associated assistants and shortcuts navigate to an assistant", async ({
    page,
    api,
    harness,
    tokenLogin,
    prefs,
}) => {
    const org = await freshOrg(api, harness, "org02");
    const suffix = uniquePart();
    const model = `e2e-model-${suffix}`;
    const agentOne = await seedAgent(api, harness.globalToken, org.id, {
        name: `Org02 Agent One ${suffix}`,
        model,
    });
    const agentTwo = await seedAgent(api, harness.globalToken, org.id, {
        name: `Org02 Agent Two ${suffix}`,
        model,
    });
    await prefs(page.context(), { mode: "advanced", theme: "light", locale: "en-US" });
    await tokenLogin(page, harness.globalToken);
    const ai = new CompanyAiPage(page, harness.baseUrl);
    await ai.gotoAi(org.id);
    await ai.expectLoaded();
    await expect(page.getByText(model, { exact: true }).first()).toBeVisible({ timeout: 30_000 });
    await expect(ai.agentsUsingMany(2)).toBeVisible({ timeout: 30_000 });
    await expect(ai.agentItem(String(agentOne.name))).toBeVisible({ timeout: 30_000 });
    await expect(ai.agentItem(String(agentTwo.name))).toBeVisible({ timeout: 30_000 });

    await ai.openAgentsButton().click();
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${org.id}/agents`);

    await ai.gotoAi(org.id);
    await ai.expectLoaded();
    await ai.advancedButtonFor(String(agentOne.name)).click();
    await expect
        .poll(() => page.url(), { timeout: 30_000 })
        .toContain(`/agents/${agentOne.id}/avancado`);

    await ai.gotoAi(org.id);
    await ai.expectLoaded();
    await ai.testAgentButton().click();
    await expect
        .poll(() => page.url(), { timeout: 30_000 })
        .toMatch(new RegExp(`/agents/(${agentOne.id}|${agentTwo.id})/test-chat`));
});

test("[ORG-03] access tab shows the org-token secret once, copies and downloads it, revokes it and the revoked token cannot sign in", async ({
    page,
    browser,
    api,
    harness,
    tokenLogin,
}) => {
    const org = await freshOrg(api, harness, "org03");
    await tokenLogin(page, harness.globalToken);
    const access = new CompanyAccessPage(page, harness.baseUrl);
    await access.gotoAccess(org.id);
    await access.expectLoaded();
    await expect(access.createKeyButton()).toBeVisible({ timeout: 30_000 });

    const label = `org03-key-${uniquePart()}`;
    const secret = (await access.createKey(label)).trim();
    expect(secret.length).toBeGreaterThan(10);

    await page.context().grantPermissions(["clipboard-read", "clipboard-write"], {
        origin: harness.baseUrl,
    });
    await access.copyKeyButton().click();
    await expect(access.keyCopiedNotice()).toBeVisible({ timeout: 15_000 });
    await expect
        .poll(
            async () =>
                page.evaluate(async () => navigator.clipboard.readText().catch(() => "")),
            { timeout: 15_000 },
        )
        .toBe(secret);

    const [download] = await Promise.all([
        page.waitForEvent("download"),
        access.downloadKeyButton().click(),
    ]);
    const downloadPath = await download.path();
    expect(downloadPath).not.toBeNull();
    const downloaded = readFileSync(downloadPath!, "utf8");
    expect(downloaded).toContain(secret);
    expect(downloaded).toContain(label);

    await access.createdCloseButton().click();
    await expect(access.createdModal()).toBeHidden({ timeout: 15_000 });
    await expect(page.getByText(secret)).toHaveCount(0);
    await expect(access.keyRow(label)).toBeVisible({ timeout: 30_000 });
    await expect(
        access.keyRow(label).getByText(t("company.accessScopeOrg"), { exact: true }),
    ).toBeVisible({ timeout: 15_000 });

    await access.revokeButtonFor(label).click();
    await expect(access.revokeDialog()).toBeVisible({ timeout: 15_000 });
    await access.revokeConfirmButton().click();
    await expect(access.revokedNotice()).toBeVisible({ timeout: 30_000 });
    await expect(access.revokedStatusFor(label)).toBeVisible({ timeout: 30_000 });
    await expect.poll(async () => access.revokeButtonFor(label).count(), { timeout: 15_000 }).toBe(0);

    await expect(
        api.request("GET", `/admin/v1/orgs/${org.id}`, secret),
    ).rejects.toMatchObject({ status: 401 });
    const loginContext = await browser.newContext();
    const loginPage = await loginContext.newPage();
    try {
        const login = new TokenLoginPage(loginPage, harness.baseUrl);
        await login.goto();
        await login.submit(secret);
        await login.expectInvalidTokenVisible();
        await expect.poll(() => loginPage.url(), { timeout: 15_000 }).toContain("/login/token");
    } finally {
        await loginContext.close().catch(() => undefined);
    }
});

test("[ORG-03] org token sees access keys read-only without create or revoke actions", async ({
    browser,
    api,
    harness,
    tokenLogin,
}) => {
    const org = await freshOrg(api, harness, "org03ro");
    const label = `org03-ro-${uniquePart()}`;
    const created = await createOrgToken(api, harness.globalToken, org.id, { label });
    const context = await browser.newContext();
    const page = await context.newPage();
    try {
        await tokenLogin(page, created.value);
        const access = new CompanyAccessPage(page, harness.baseUrl);
        await access.gotoAccess(org.id);
        await access.expectLoaded();
        await expect(access.forbiddenBanner()).toBeVisible({ timeout: 30_000 });
        await expect.poll(async () => access.createKeyButton().count(), { timeout: 15_000 }).toBe(0);
        await expect
            .poll(
                async () =>
                    page.getByRole("button", { name: t("company.accessRevoke"), exact: true }).count(),
                { timeout: 15_000 },
            )
            .toBe(0);
        await expect(page.getByText(label, { exact: true }).first()).toBeVisible({
            timeout: 30_000,
        });
    } finally {
        await context.close().catch(() => undefined);
    }
});

test("[ORG-04] backup tab exports valid json, imports into a new org, refuses overwrite and refuses oversize", async ({
    page,
    api,
    harness,
    tokenLogin,
}) => {
    const source = await freshOrg(api, harness, "org04src");
    const agentName = `Org04 Agent ${uniquePart()}`;
    const agent = await seedAgent(api, harness.globalToken, source.id, { name: agentName });
    await tokenLogin(page, harness.globalToken);
    const backup = new CompanyBackupPage(page, harness.baseUrl);
    await backup.gotoBackup(source.id);
    await backup.expectLoaded();

    const [download] = await Promise.all([
        page.waitForEvent("download"),
        backup.downloadButton().click(),
    ]);
    expect(download.suggestedFilename()).toContain(".json");
    await expect(backup.downloadedNotice()).toBeVisible({ timeout: 30_000 });
    const downloadPath = await download.path();
    expect(downloadPath).not.toBeNull();
    const exportText = readFileSync(downloadPath!, "utf8");
    const parsed = JSON.parse(exportText) as {
        format?: unknown;
        format_version?: unknown;
        source_org?: { slug?: unknown };
        tables?: Record<string, unknown>;
    };
    expect(typeof parsed.format).toBe("string");
    expect(parsed.format_version).toBe(2);
    expect(parsed.source_org?.slug).toBe(source.slug);
    const exportedAgents = parsed.tables?.["agents"] as Array<{ id?: unknown }> | undefined;
    expect(exportedAgents?.some((item) => item.id === agent.id)).toBe(true);

    await api.request(
        "DELETE",
        `/admin/v1/orgs/${source.id}?force=true`,
        harness.globalToken,
    );
    const target = await freshOrg(api, harness, "org04dst");
    await backup.gotoBackup(target.id);
    await backup.expectLoaded();
    await backup.fileInput().setInputFiles({
        name: "org04-backup.json",
        mimeType: "application/json",
        buffer: Buffer.from(exportText, "utf8"),
    });
    await backup.importChosenFile();
    await expect(backup.reportWrittenBanner()).toBeVisible({ timeout: 60_000 });
    await expect(backup.reportTotals()).toBeVisible({ timeout: 15_000 });
    await expect
        .poll(
            async () => {
                const agents = await api.request<{ items: Array<{ name?: string }> }>(
                    "GET",
                    `/admin/v1/orgs/${target.id}/agents?limit=200`,
                    harness.globalToken,
                );
                return agents.items.some((item) => item.name === agentName);
            },
            { timeout: 30_000 },
        )
        .toBe(true);

    await backup.fileInput().setInputFiles({
        name: "org04-backup.json",
        mimeType: "application/json",
        buffer: Buffer.from(exportText, "utf8"),
    });
    await backup.importChosenFile();
    await expect(backup.overwriteTitle()).toBeVisible({ timeout: 60_000 });
    await backup.cancelConfirmButton().click();
    await expect(backup.confirmDialog()).toBeHidden({ timeout: 15_000 });
    await expect(backup.overwriteAuthorizeButton()).toBeDisabled();
    await backup.overwriteCheckbox().check();
    await expect(backup.overwriteAuthorizeButton()).toBeEnabled({ timeout: 15_000 });
    await backup.overwriteAuthorizeButton().click();
    await expect(backup.reportWrittenBanner()).toBeVisible({ timeout: 60_000 });

    const oversizePath = join(tmpdir(), `org04-oversize-${uniquePart()}.json`);
    writeFileSync(oversizePath, Buffer.alloc(64 * 1024 * 1024 + 1, 0x78));
    try {
        await backup.fileInput().setInputFiles(oversizePath);
        await expect(backup.tooLargeError()).toBeVisible({ timeout: 30_000 });
        await expect(backup.importButton()).toBeDisabled();
    } finally {
        rmSync(oversizePath, { force: true });
    }
});

test("[ORG-05] companies list searches and filters by status, creates a company and switches context to it", async ({
    page,
    api,
    harness,
    tokenLogin,
}) => {
    const active = await freshOrg(api, harness, "org05a");
    const archived = await freshOrg(api, harness, "org05arch");
    await setOrgStatus(harness, archived.id, "archived");

    await tokenLogin(page, harness.globalToken);
    const companies = new CompaniesPage(page, harness.baseUrl);
    await companies.gotoCompanies();
    await companies.expectLoaded();
    await expect(companies.rowFor(active.name)).toBeVisible({ timeout: 30_000 });
    await expect(companies.rowFor(archived.name)).toBeVisible({ timeout: 30_000 });

    await companies.searchInput().fill(active.slug);
    await expect(companies.rowFor(active.name)).toBeVisible({ timeout: 30_000 });
    await expect.poll(async () => companies.rowFor(archived.name).count(), {
        timeout: 15_000,
    }).toBe(0);
    await companies.searchInput().fill("");
    await expect(companies.rowFor(archived.name)).toBeVisible({ timeout: 30_000 });

    await companies.statusFilter().selectOption("archived");
    await expect(companies.rowFor(archived.name)).toBeVisible({ timeout: 30_000 });
    await expect.poll(async () => companies.rowFor(active.name).count(), {
        timeout: 15_000,
    }).toBe(0);
    await companies.statusFilter().selectOption("active");
    await expect(companies.rowFor(active.name)).toBeVisible({ timeout: 30_000 });
    await expect.poll(async () => companies.rowFor(archived.name).count(), {
        timeout: 15_000,
    }).toBe(0);
    await companies.statusFilter().selectOption("all");

    const newName = `E2E org05 created ${uniquePart()}`;
    await companies.newCompanyButton().click();
    await expect(companies.drawer()).toBeVisible({ timeout: 15_000 });
    await companies.formNameInput().fill(newName);
    await companies.createAndOpenButton().click();
    await expect.poll(() => page.url(), { timeout: 30_000 }).toMatch(/\/orgs\/[^/]+\/inicio/);
    const createdId = page.url().match(/\/orgs\/([^/]+)\/inicio/)?.[1] ?? "";
    expect(createdId).not.toBe("");
    expect((await getOrg(api, harness.globalToken, createdId)).name).toBe(newName);

    await companies.gotoCompanies();
    await companies.expectLoaded();
    await expect(companies.rowFor(newName)).toBeVisible({ timeout: 30_000 });
    await companies.openButtonFor(newName).click();
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${createdId}/inicio`);
});

test("[ORG-05] companies list exports a backup from the row menu and deletes a company", async ({
    page,
    api,
    harness,
    tokenLogin,
}) => {
    const source = await freshOrg(api, harness, "org05exp");
    await seedAgent(api, harness.globalToken, source.id, {
        name: `Org05 Agent ${uniquePart()}`,
    });
    const disposable = await freshOrg(api, harness, "org05del");

    await tokenLogin(page, harness.globalToken);
    const companies = new CompaniesPage(page, harness.baseUrl);
    await companies.gotoCompanies();
    await companies.expectLoaded();
    await expect(companies.rowFor(source.name)).toBeVisible({ timeout: 30_000 });

    await companies.openRowMenu(source.name);
    const [download] = await Promise.all([
        page.waitForEvent("download"),
        companies.exportMenuItem().click(),
    ]);
    await expect(companies.exportedNotice()).toBeVisible({ timeout: 30_000 });
    const downloadPath = await download.path();
    expect(downloadPath).not.toBeNull();
    const parsed = JSON.parse(readFileSync(downloadPath!, "utf8")) as {
        source_org?: { slug?: unknown };
    };
    expect(parsed.source_org?.slug).toBe(source.slug);

    await expect(companies.rowFor(disposable.name)).toBeVisible({ timeout: 30_000 });
    await companies.openRowMenu(disposable.name);
    await companies.deleteMenuItem().click();
    await expect(companies.deleteDialog()).toBeVisible({ timeout: 15_000 });
    await expect(companies.deleteConfirmButton()).toBeDisabled();
    await companies.deleteTypeInput(disposable.name).fill(disposable.name);
    await expect(companies.deleteConfirmButton()).toBeEnabled({ timeout: 15_000 });
    await companies.deleteConfirmButton().click();
    await expect(companies.deleteDialog()).toBeHidden({ timeout: 30_000 });
    await expect.poll(async () => companies.rowFor(disposable.name).count(), {
        timeout: 30_000,
    }).toBe(0);
    await expect(
        api.request("GET", `/admin/v1/orgs/${disposable.id}`, harness.globalToken),
    ).rejects.toMatchObject({ status: 404 });
});
