import { expect, type Locator, type Page } from "@playwright/test";
import { t } from "../fixtures/i18n";

function escapeRegExp(value: string): string {
    return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export class HomePage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async gotoHome(orgId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/inicio`);
    }

    heading(text: string): Locator {
        return this.page.getByRole("heading", { name: text });
    }

    liveHero(): Locator {
        return this.heading(t("home.heroLiveTitle"));
    }

    emptyHero(): Locator {
        return this.heading(t("home.heroEmptyTitle"));
    }

    stepsRegion(): Locator {
        return this.page.locator(".poph-hm-steps");
    }

    stepLink(title: string): Locator {
        return this.stepsRegion().getByRole("link", { name: new RegExp(escapeRegExp(title)) });
    }

    operationHeading(): Locator {
        return this.page.getByRole("heading", { name: t("home.operationTitle") });
    }

    progress(done: number, total = 5): Locator {
        return this.page.getByText(t("home.nextStepsProgress", { done, total }), { exact: true });
    }

    dismissButton(): Locator {
        return this.page.getByRole("button", { name: t("home.heroDismiss") });
    }

    startSetupButton(): Locator {
        return this.page.getByRole("button", { name: t("home.heroEmptyAction"), exact: true });
    }

    operationLink(title: string): Locator {
        return this.page.getByRole("link", { name: new RegExp(escapeRegExp(title)) });
    }

    async expectLive(timeout = 30_000): Promise<void> {
        await expect(this.liveHero()).toBeVisible({ timeout });
        await expect(this.operationHeading()).toBeVisible({ timeout });
    }
}

export class CompanyPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async gotoCompany(orgId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/empresa/dados`);
    }

    nameInput(): Locator {
        return this.page.getByRole("textbox", { name: t("company.name") });
    }

    saveButton(): Locator {
        return this.page.getByRole("button", { name: t("company.save"), exact: true });
    }

    savedNotice(): Locator {
        return this.page.getByText(t("company.saved"), { exact: true });
    }

    async rename(name: string): Promise<void> {
        await expect(this.nameInput()).toBeVisible({ timeout: 30_000 });
        await expect.poll(async () => this.nameInput().inputValue(), { timeout: 30_000 }).not.toBe("");
        await this.nameInput().fill(name);
        await expect(this.saveButton()).toBeEnabled({ timeout: 15_000 });
        await this.saveButton().click();
        await expect(this.savedNotice()).toBeVisible({ timeout: 30_000 });
    }
}

export class WizardPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async gotoNew(orgId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/agents/new`);
    }

    heading(): Locator {
        return this.page.getByRole("heading", { name: t("agentWizard.pageTitle") });
    }

    nameInput(): Locator {
        return this.page.getByLabel(t("agentWizard.nameLabel"));
    }

    newDepartmentButton(): Locator {
        return this.page.getByRole("button", { name: t("agentWizard.newDepartment"), exact: true });
    }

    dialog(): Locator {
        return this.page.getByRole("dialog", { name: t("agentWizard.newDepartmentTitle") });
    }

    departmentNameInput(): Locator {
        return this.dialog().getByLabel(t("agentWizard.newDepartmentName"));
    }

    createDepartmentButton(): Locator {
        return this.dialog().getByRole("button", {
            name: t("agentWizard.newDepartmentSubmit"),
            exact: true,
        });
    }

    nextButton(stepLabelKey: Parameters<typeof t>[0]): Locator {
        return this.page.getByRole("button", {
            name: t("agentWizard.next", { step: t(stepLabelKey) }),
        });
    }

    createButton(): Locator {
        return this.page.getByRole("button", { name: t("agentWizard.create"), exact: true });
    }

    async createAssistantWithNewDepartment(
        agentName: string,
        departmentName: string,
    ): Promise<void> {
        await expect(this.nameInput()).toBeVisible({ timeout: 30_000 });
        await this.nameInput().fill(agentName);
        await this.newDepartmentButton().click();
        await expect(this.dialog()).toBeVisible({ timeout: 15_000 });
        await this.departmentNameInput().fill(departmentName);
        await this.createDepartmentButton().click();
        await expect(this.dialog()).toBeHidden({ timeout: 15_000 });
        const departmentSelect = this.page.getByRole("combobox", {
            name: t("agentWizard.departmentLabel"),
        });
        await expect
            .poll(() => departmentSelect.inputValue(), { timeout: 15_000 })
            .not.toBe("");
        await this.nextButton("agentTabs.speech").click();
        await expect(this.page.getByRole("heading", { name: t("agentWizard.step2Title") })).toBeVisible({
            timeout: 15_000,
        });
        await this.nextButton("agentTabs.knowledge").click();
        await expect(this.page.getByRole("heading", { name: t("agentWizard.step3Title") })).toBeVisible({
            timeout: 15_000,
        });
        await this.nextButton("agentWizard.stepReview").click();
        await expect(this.page.getByRole("heading", { name: t("agentWizard.step4Title") })).toBeVisible({
            timeout: 15_000,
        });
        await this.createButton().click();
        await expect
            .poll(() => this.page.url(), { timeout: 30_000 })
            .toMatch(/\/agents\/[^/]+\/instructions/);
    }
}

export class KnowledgePage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async gotoKnowledge(orgId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/knowledge`);
    }

    addButton(): Locator {
        return this.page.getByRole("button", { name: new RegExp(escapeRegExp(t("library.addKnowledge"))) });
    }

    emptyGroupItem(): Locator {
        return this.page.getByRole("menuitem", { name: t("library.addEmptyGroup") });
    }

    drawer(): Locator {
        return this.page.getByRole("dialog", { name: t("library.groupCreateTitle") });
    }

    groupNameInput(): Locator {
        return this.drawer().getByRole("textbox", { name: t("library.groupName") });
    }

    agentCheckbox(agentName: string): Locator {
        return this.drawer().getByLabel(new RegExp(escapeRegExp(agentName)));
    }

    createButton(): Locator {
        return this.drawer().getByRole("button", { name: t("library.groupCreate"), exact: true });
    }

    async createGroup(name: string, agentName?: string): Promise<void> {
        await expect(this.addButton().first()).toBeVisible({ timeout: 30_000 });
        await this.addButton().first().click();
        await expect(this.emptyGroupItem()).toBeVisible({ timeout: 15_000 });
        await this.emptyGroupItem().click();
        await expect(this.drawer()).toBeVisible({ timeout: 15_000 });
        await this.groupNameInput().fill(name);
        if (agentName !== undefined) {
            const checkbox = this.agentCheckbox(agentName).first();
            await expect(checkbox).toBeVisible({ timeout: 15_000 });
            await checkbox.click();
        }
        await this.createButton().click();
        await expect
            .poll(
                async () => {
                    if ((await this.drawer().count()) === 0) {
                        return true;
                    }
                    return !(await this.drawer().first().isVisible());
                },
                { timeout: 30_000 },
            )
            .toBe(true);
        await expect(this.page.getByText(name).first()).toBeVisible({ timeout: 30_000 });
    }
}

export class WhatsappPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async gotoConnect(orgId: string, agentId: string): Promise<void> {
        const query = `passo=1&agente=${encodeURIComponent(agentId)}`;
        await this.page.goto(
            `${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/channels/whatsapp/connect?${query}`,
        );
    }

    nextDeviceButton(): Locator {
        return this.page.getByRole("button", { name: t("whatsapp.nextDevice") });
    }

    qrImage(): Locator {
        return this.page.getByRole("img", { name: t("whatsapp.qrTitle") });
    }

    checkConnectionButton(): Locator {
        return this.page.getByRole("button", { name: t("whatsapp.checkConnection") });
    }

    testHeading(): Locator {
        return this.page.getByRole("heading", { name: t("whatsapp.testRealTitle") });
    }

    finishButton(): Locator {
        return this.page.getByRole("button", { name: t("whatsapp.finish") });
    }

    finishToTeamButton(): Locator {
        return this.page.getByRole("button", { name: t("whatsapp.finishToTeam") });
    }

    backToTeamButton(): Locator {
        return this.page.getByRole("button", { name: t("whatsapp.backToTeam") });
    }

    cancelButton(): Locator {
        return this.page.getByRole("button", { name: t("whatsapp.cancel"), exact: true });
    }

    teamMembersGroup(): Locator {
        return this.page.getByRole("group", { name: t("whatsapp.teamMembers") });
    }

    memberOption(name: string): Locator {
        return this.teamMembersGroup().getByRole("button", {
            name: new RegExp(escapeRegExp(name)),
        });
    }

    agentOption(name: string): Locator {
        return this.page
            .locator(".poph-ch-wiz__agent:not(.poph-ch-wiz__agent--no-assistant)")
            .filter({ hasText: name })
            .first();
    }

    connectedMemberBanner(name: string): Locator {
        return this.page.getByText(t("whatsapp.connectedTextMember", { name })).first();
    }

    testRealText(text: string): Locator {
        return this.page.getByText(text, { exact: true });
    }

    openConversationsButton(): Locator {
        return this.page.getByRole("button", { name: t("whatsapp.openConversations") });
    }

    conflictAlert(): Locator {
        return this.page.getByRole("alert").filter({ hasText: t("whatsapp.numberInUseTitle") }).first();
    }

    disconnectDuplicateButton(): Locator {
        return this.conflictAlert().getByRole("button", {
            name: t("whatsapp.numberInUseDisconnect"),
            exact: true,
        });
    }

    memberSelectionSummary(name: string): Locator {
        return this.page.getByText(t("whatsapp.memberSummary", { name }), { exact: true }).first();
    }

    async expectQrVisible(timeout = 60_000): Promise<void> {
        await expect(this.qrImage()).toBeVisible({ timeout });
    }

    async expectConnected(timeout = 60_000): Promise<void> {
        await expect(this.testHeading()).toBeVisible({ timeout });
        await expect(this.finishButton()).toBeVisible({ timeout });
    }

    async expectMemberConnected(name: string, timeout = 60_000): Promise<void> {
        await expect(this.testHeading()).toBeVisible({ timeout });
        await expect(this.connectedMemberBanner(name)).toBeVisible({ timeout });
        await expect(this.finishButton()).toBeVisible({ timeout });
    }
}

