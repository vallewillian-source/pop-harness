import { expect, type Locator, type Page } from "@playwright/test";
import { t } from "../fixtures/i18n";

function escapeRegExp(value: string): string {
    return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export function toneOf(className: string): string {
    const match = /--tone-(\d+)/.exec(className);
    return match === null ? "" : (match[1] ?? "");
}

export class TeamPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async goto(orgId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/departamentos`);
    }

    emptyTitle(): Locator {
        return this.page.getByRole("heading", { name: t("team.emptyTitle") });
    }

    createFirstButton(): Locator {
        return this.page.getByRole("button", { name: t("team.emptyAction") });
    }

    newButton(): Locator {
        return this.page.getByRole("button", { name: new RegExp(escapeRegExp(t("team.newDepartment"))) });
    }

    row(name: string): Locator {
        return this.page.getByRole("row").filter({ hasText: name }).first();
    }

    rowAvatar(name: string): Locator {
        return this.row(name).locator(".poph-department-avatar");
    }

    async rowTone(name: string, timeout = 30_000): Promise<string> {
        await expect(this.rowAvatar(name)).toBeVisible({ timeout });
        return toneOf((await this.rowAvatar(name).getAttribute("class")) ?? "");
    }

    notice(text: string): Locator {
        return this.page.getByText(text, { exact: true });
    }

    drawer(): Locator {
        return this.page.getByRole("dialog").first();
    }

    nameInput(): Locator {
        return this.drawer().getByLabel(t("team.fieldName"));
    }

    descriptionInput(): Locator {
        return this.drawer().getByLabel(t("team.fieldDescription"));
    }

    createButton(): Locator {
        return this.drawer().getByRole("button", { name: t("team.create"), exact: true });
    }

    saveButton(): Locator {
        return this.drawer().getByRole("button", { name: t("team.save"), exact: true });
    }

    cancelButton(): Locator {
        return this.drawer().getByRole("button", { name: t("team.cancel"), exact: true });
    }

    async createDepartment(name: string, description: string): Promise<void> {
        await expect(this.createFirstButton()).toBeVisible({ timeout: 30_000 });
        await this.createFirstButton().click();
        await expect(this.drawer()).toBeVisible({ timeout: 15_000 });
        await this.nameInput().fill(name);
        await this.descriptionInput().fill(description);
        await this.createButton().click();
        await expect(this.notice(t("team.createdDepartment"))).toBeVisible({ timeout: 30_000 });
        await expect(this.drawer()).toBeHidden({ timeout: 15_000 });
        await expect(this.row(name)).toBeVisible({ timeout: 30_000 });
    }

    async editDepartment(currentName: string, nextName: string, nextDescription: string): Promise<void> {
        await this.row(currentName).click();
        await expect(this.drawer()).toBeVisible({ timeout: 15_000 });
        await expect.poll(() => this.nameInput().inputValue(), { timeout: 15_000 }).toBe(currentName);
        await this.nameInput().fill(nextName);
        await this.descriptionInput().fill(nextDescription);
        await this.saveButton().click();
        await expect(this.notice(t("team.savedDepartment"))).toBeVisible({ timeout: 30_000 });
        await expect(this.drawer()).toBeHidden({ timeout: 15_000 });
        await expect(this.row(nextName)).toBeVisible({ timeout: 30_000 });
    }

    statusFilter(): Locator {
        return this.page.getByRole("combobox", { name: t("team.statusFilter") });
    }

    async setStatusFilter(label: string): Promise<void> {
        await expect(this.statusFilter()).toBeVisible({ timeout: 15_000 });
        await this.statusFilter().selectOption({ label });
    }

    rowActionsButton(name: string): Locator {
        return this.page.getByRole("button", { name: t("team.rowActions", { name }) });
    }

    menuItem(label: string): Locator {
        return this.page.getByRole("menuitem", { name: label });
    }

    activeSwitch(): Locator {
        return this.drawer().getByRole("switch", { name: t("team.activeLabel") });
    }

    async deactivateDepartment(name: string): Promise<void> {
        await this.row(name).click();
        await expect(this.drawer()).toBeVisible({ timeout: 15_000 });
        await expect.poll(() => this.nameInput().inputValue(), { timeout: 15_000 }).toBe(name);
        await this.activeSwitch().click();
        await this.saveButton().click();
        await expect(this.notice(t("team.savedDepartment"))).toBeVisible({ timeout: 30_000 });
        await expect(this.drawer()).toBeHidden({ timeout: 15_000 });
    }

    deleteDialog(): Locator {
        return this.page.getByRole("dialog").filter({ hasText: t("team.deleteTitle") }).first();
    }

    async deleteDepartment(name: string): Promise<void> {
        await this.rowActionsButton(name).click();
        await this.menuItem(t("team.deleteDepartment")).click();
        await expect(this.deleteDialog()).toBeVisible({ timeout: 15_000 });
        await this.deleteDialog().getByRole("textbox").first().fill(name);
        await this.deleteDialog()
            .getByRole("button", { name: t("team.deleteConfirm"), exact: true })
            .click();
        await expect(this.notice(t("team.deletedDepartment"))).toBeVisible({ timeout: 30_000 });
        await expect(this.deleteDialog()).toBeHidden({ timeout: 15_000 });
    }

    railDepartmentLink(name: string): Locator {
        return this.page.locator(".poph-navrail__item").filter({ hasText: name }).first();
    }

    railAvatar(name: string): Locator {
        return this.railDepartmentLink(name).locator(".poph-department-avatar").first();
    }

    async railTone(name: string, timeout = 30_000): Promise<string> {
        await expect(this.railAvatar(name)).toBeVisible({ timeout });
        return toneOf((await this.railAvatar(name).getAttribute("class")) ?? "");
    }

    conversationHeaderSeal(): Locator {
        return this.page.locator(".poph-conv-head__dept-seal");
    }

    async conversationHeaderTone(timeout = 30_000): Promise<string> {
        await expect(this.conversationHeaderSeal()).toBeVisible({ timeout });
        return toneOf((await this.conversationHeaderSeal().getAttribute("class")) ?? "");
    }
}
