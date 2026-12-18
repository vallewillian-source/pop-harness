import { expect, type Locator, type Page } from "@playwright/test";
import { t, type Tx } from "../fixtures/i18n";

function escapeRegExp(value: string): string {
    return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function templatePattern(key: Tx): RegExp {
    const parts = t(key)
        .split(/\{\w+\}/g)
        .map((part) => escapeRegExp(part));
    return new RegExp(parts.join(".*"));
}

export class CompanyDataPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async gotoData(orgId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/empresa/dados`);
    }

    nameInput(): Locator {
        return this.page.getByRole("textbox", { name: t("company.name") });
    }

    descriptionInput(): Locator {
        return this.page.getByRole("textbox", { name: t("company.descriptionLabel") });
    }

    retentionSelect(): Locator {
        return this.page.getByRole("combobox", { name: t("company.retentionLabel") });
    }

    saveButton(): Locator {
        return this.page.getByRole("button", { name: t("company.save"), exact: true });
    }

    savedNotice(): Locator {
        return this.page.getByText(t("company.saved"), { exact: true });
    }

    conflictTitle(): Locator {
        return this.page.getByText(t("company.conflictTitle"), { exact: true });
    }

    conflictBody(): Locator {
        return this.page.getByText(templatePattern("company.conflictBody"));
    }

    reloadButton(): Locator {
        return this.page.getByRole("button", { name: t("company.reload"), exact: true });
    }

    archiveButton(): Locator {
        return this.page.getByRole("button", { name: t("company.archive"), exact: true });
    }

    archiveDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("company.archiveTitle") });
    }

    archiveConfirmButton(): Locator {
        return this.archiveDialog().getByRole("button", {
            name: t("company.archiveAction"),
            exact: true,
        });
    }

    archivedBannerTitle(): Locator {
        return this.page.getByText(t("company.archivedBannerTitle"), { exact: true }).first();
    }

    reactivateButton(): Locator {
        return this.page.getByRole("button", { name: t("company.reactivate"), exact: true }).first();
    }

    unarchivedNotice(): Locator {
        return this.page.getByText(t("company.unarchived"), { exact: true });
    }

    deleteButton(): Locator {
        return this.page.getByRole("button", { name: t("company.delete"), exact: true });
    }

    deleteDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("company.deleteTitle") });
    }

    deleteTypeInput(resource: string): Locator {
        return this.deleteDialog().getByLabel(
            new RegExp(
                `${escapeRegExp(t("orgs.deleteTypePrefix"))}.*${escapeRegExp(resource)}.*${escapeRegExp(t("orgs.deleteTypeSuffix"))}`,
            ),
        );
    }

    deleteConfirmButton(): Locator {
        return this.deleteDialog().getByRole("button", {
            name: t("company.deleteConfirm"),
            exact: true,
        });
    }

    deleteRefusedTitle(): Locator {
        return this.page.getByText(t("orgs.deleteRefusedTitle"), { exact: true });
    }

    deleteForceCheckbox(): Locator {
        return this.deleteDialog().getByRole("checkbox", {
            name: new RegExp(escapeRegExp(t("company.deleteForceLabel"))),
        });
    }

    deleteCancelButton(): Locator {
        return this.deleteDialog().getByRole("button", {
            name: t("common.cancel"),
            exact: true,
        });
    }

    async expectLoaded(): Promise<void> {
        await expect(this.nameInput()).toBeVisible({ timeout: 30_000 });
        await expect.poll(() => this.nameInput().inputValue(), { timeout: 30_000 }).not.toBe("");
    }

    async save(): Promise<void> {
        await expect(this.saveButton()).toBeEnabled({ timeout: 15_000 });
        await this.saveButton().click();
        await expect(this.savedNotice()).toBeVisible({ timeout: 30_000 });
    }

    async archive(): Promise<void> {
        await this.archiveButton().click();
        await expect(this.archiveDialog()).toBeVisible({ timeout: 15_000 });
        await this.archiveConfirmButton().click();
        await expect(this.archivedBannerTitle()).toBeVisible({ timeout: 30_000 });
    }
}

export class CompanyAiPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async gotoAi(orgId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/empresa/ia`);
    }

    title(): Locator {
        return this.page.getByRole("heading", { name: t("company.aiTitle") });
    }

    modelsInUseHeading(): Locator {
        return this.page.getByRole("heading", { name: t("company.aiModelsInUse") });
    }

    agentsUsingOne(): Locator {
        return this.page.getByText(t("company.aiAgentsUsingOne"));
    }

    agentsUsingMany(count: number): Locator {
        return this.page.getByText(t("company.aiAgentsUsingMany", { count }));
    }

    agentItem(name: string): Locator {
        return this.page.getByRole("listitem").filter({ hasText: name });
    }

    openAgentsButton(): Locator {
        return this.page.getByRole("button", { name: t("company.aiOpenAgents"), exact: true });
    }

    testAgentButton(): Locator {
        return this.page.getByRole("button", { name: t("company.aiTestAgent"), exact: true });
    }

    advancedButtonFor(name: string): Locator {
        return this.agentItem(name).getByRole("button", {
            name: t("company.aiAdvancedTitle"),
            exact: true,
        });
    }

    async expectLoaded(): Promise<void> {
        await expect(this.title()).toBeVisible({ timeout: 30_000 });
        await expect(this.modelsInUseHeading()).toBeVisible({ timeout: 30_000 });
    }
}

export class CompanyAccessPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async gotoAccess(orgId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/empresa/acesso`);
    }

    heading(): Locator {
        return this.page.getByRole("heading", { name: t("company.accessTitle") });
    }

    forbiddenBanner(): Locator {
        return this.page.getByText(t("company.accessForbidden"), { exact: true });
    }

    createKeyButton(): Locator {
        return this.page.getByRole("button", { name: t("company.accessNew"), exact: true }).first();
    }

    drawer(): Locator {
        return this.page.getByRole("dialog", { name: t("company.accessCreateTitle") });
    }

    keyNameInput(): Locator {
        return this.drawer().getByRole("textbox", { name: t("company.accessCreateName") });
    }

    drawerCreateButton(): Locator {
        return this.drawer().getByRole("button", {
            name: t("company.accessCreateAction"),
            exact: true,
        });
    }

    createdModal(): Locator {
        return this.page.getByRole("dialog", { name: t("company.accessCreatedTitle") });
    }

    secretCode(): Locator {
        return this.createdModal().locator("code");
    }

    copyKeyButton(): Locator {
        return this.createdModal().getByRole("button", {
            name: t("company.accessCopyKey"),
            exact: true,
        });
    }

    downloadKeyButton(): Locator {
        return this.createdModal().getByRole("button", {
            name: t("company.accessDownloadKey"),
            exact: true,
        });
    }

    createdCloseButton(): Locator {
        return this.createdModal()
            .getByRole("contentinfo")
            .getByRole("button", { name: t("company.accessClose"), exact: true });
    }

    keyCopiedNotice(): Locator {
        return this.page.getByText(t("company.accessKeyCopied"), { exact: true });
    }

    keyRow(label: string): Locator {
        return this.page.getByRole("row", { name: new RegExp(escapeRegExp(label)) });
    }

    revokeButtonFor(label: string): Locator {
        return this.keyRow(label).getByRole("button", {
            name: t("company.accessRevoke"),
            exact: true,
        });
    }

    revokeDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("company.accessRevokeTitle") });
    }

    revokeConfirmButton(): Locator {
        return this.revokeDialog().getByRole("button", {
            name: t("company.accessRevokeConfirm"),
            exact: true,
        });
    }

    revokedNotice(): Locator {
        return this.page.getByText(t("company.accessRevoked"), { exact: true });
    }

    revokedStatusFor(label: string): Locator {
        return this.keyRow(label).getByText(t("company.accessStatusRevoked"), { exact: true });
    }

    async expectLoaded(): Promise<void> {
        await expect(this.heading()).toBeVisible({ timeout: 30_000 });
    }

    async createKey(label: string): Promise<string> {
        await this.createKeyButton().click();
        await expect(this.drawer()).toBeVisible({ timeout: 15_000 });
        await this.keyNameInput().fill(label);
        await this.drawerCreateButton().click();
        await expect(this.createdModal()).toBeVisible({ timeout: 30_000 });
        await expect(this.secretCode()).toBeVisible({ timeout: 15_000 });
        return (await this.secretCode().textContent()) ?? "";
    }
}

export class CompanyBackupPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async gotoBackup(orgId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/empresa/backup`);
    }

    exportHeading(): Locator {
        return this.page.getByRole("heading", { name: t("orgs.backupExportHeading") });
    }

    downloadButton(): Locator {
        return this.page.getByRole("button", { name: t("orgs.backupDownload"), exact: true });
    }

    downloadedNotice(): Locator {
        return this.page.getByText(templatePattern("orgs.backupDownloaded"));
    }

    fileInput(): Locator {
        return this.page.getByLabel(t("orgs.backupFileLabel"), { exact: true });
    }

    tooLargeError(): Locator {
        return this.page.getByText(templatePattern("orgs.backupFileTooLarge"));
    }

    importButton(): Locator {
        return this.page.getByRole("button", { name: t("orgs.backupImportButton"), exact: true });
    }

    confirmDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("orgs.backupConfirmTitle") });
    }

    confirmImportButton(): Locator {
        return this.confirmDialog().getByRole("button", {
            name: t("orgs.backupConfirmAction"),
            exact: true,
        });
    }

    cancelConfirmButton(): Locator {
        return this.confirmDialog().getByRole("button", {
            name: t("common.cancel"),
            exact: true,
        });
    }

    overwriteTitle(): Locator {
        return this.page.getByText(new RegExp(escapeRegExp(t("orgs.backupOverwriteTitle"))));
    }

    overwriteCheckbox(): Locator {
        return this.page.getByRole("checkbox", {
            name: new RegExp(escapeRegExp(t("orgs.backupOverwriteConfirm"))),
        });
    }

    overwriteAuthorizeButton(): Locator {
        return this.page.getByRole("button", {
            name: t("orgs.backupOverwriteConfirm"),
            exact: true,
        });
    }

    reportWrittenBanner(): Locator {
        return this.page.getByText(t("orgs.backupReportWritten"), { exact: true });
    }

    reportTotals(): Locator {
        return this.page.getByText(templatePattern("orgs.backupReportTotals"));
    }

    async expectLoaded(): Promise<void> {
        await expect(this.exportHeading()).toBeVisible({ timeout: 30_000 });
        await expect(this.downloadButton()).toBeVisible({ timeout: 30_000 });
    }

    async importChosenFile(): Promise<void> {
        await this.importButton().click();
        await expect(this.confirmDialog()).toBeVisible({ timeout: 15_000 });
        await this.confirmImportButton().click();
    }
}

export class CompaniesPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async gotoCompanies(): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs`);
    }

    heading(): Locator {
        return this.page.getByRole("heading", { name: t("companies.pageTitle") });
    }

    searchInput(): Locator {
        return this.page.getByLabel(t("companies.searchLabel"), { exact: true });
    }

    statusFilter(): Locator {
        return this.page.getByLabel(t("companies.statusFilter"), { exact: true });
    }

    newCompanyButton(): Locator {
        return this.page.getByRole("button", { name: t("companies.newCompany"), exact: true });
    }

    drawer(): Locator {
        return this.page.getByRole("dialog", { name: t("companies.newTitle") });
    }

    formNameInput(): Locator {
        return this.drawer().getByRole("textbox", { name: t("companies.formName") });
    }

    createAndOpenButton(): Locator {
        return this.drawer().getByRole("button", {
            name: t("companies.createAndOpen"),
            exact: true,
        });
    }

    filteredTitle(): Locator {
        return this.page.getByRole("heading", { name: t("companies.filteredTitle") });
    }

    rowFor(name: string): Locator {
        return this.page.getByRole("row", { name: new RegExp(escapeRegExp(name)) });
    }

    openButtonFor(name: string): Locator {
        return this.rowFor(name).getByRole("button", {
            name: t("companies.open"),
            exact: true,
        });
    }

    rowMenuButtonFor(name: string): Locator {
        return this.rowFor(name).getByRole("button", {
            name: t("companies.rowActions", { name }),
            exact: true,
        });
    }

    exportMenuItem(): Locator {
        return this.page.getByRole("menuitem", { name: t("companies.export"), exact: true });
    }

    deleteMenuItem(): Locator {
        return this.page.getByRole("menuitem", { name: t("companies.delete"), exact: true });
    }

    exportedNotice(): Locator {
        return this.page.getByText(templatePattern("companies.exported"));
    }

    deleteDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("companies.deleteTitle") });
    }

    deleteTypeInput(resource: string): Locator {
        return this.deleteDialog().getByLabel(
            new RegExp(
                `${escapeRegExp(t("orgs.deleteTypePrefix"))}.*${escapeRegExp(resource)}.*${escapeRegExp(t("orgs.deleteTypeSuffix"))}`,
            ),
        );
    }

    deleteConfirmButton(): Locator {
        return this.deleteDialog().getByRole("button", {
            name: t("companies.deleteConfirm"),
            exact: true,
        });
    }

    async expectLoaded(): Promise<void> {
        await expect(this.heading()).toBeVisible({ timeout: 30_000 });
    }

    async openRowMenu(name: string): Promise<void> {
        await this.rowMenuButtonFor(name).click();
        await expect(this.exportMenuItem()).toBeVisible({ timeout: 15_000 });
    }
}
