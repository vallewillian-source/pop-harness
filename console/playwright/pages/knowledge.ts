import { expect, type Locator, type Page } from "@playwright/test";
import { t } from "../fixtures/i18n";

function escapeRegExp(value: string): string {
    return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export class KnowledgeLibraryPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async gotoKnowledge(orgId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/knowledge`);
    }

    searchNotReadyTitle(): Locator {
        return this.page.getByText(t("common.searchNotReadyTitle"));
    }

    searchNotReadyBody(): Locator {
        return this.page.getByText(t("common.searchNotReadyBody"));
    }

    addButton(): Locator {
        return this.page.getByRole("button", {
            name: new RegExp(escapeRegExp(t("library.addKnowledge"))),
        });
    }

    addMenuItem(label: string): Locator {
        return this.page.getByRole("menuitem", { name: label });
    }

    async openAddMenu(): Promise<void> {
        await expect(this.addButton().first()).toBeVisible({ timeout: 30_000 });
        await this.addButton().first().click();
    }

    groupDrawer(): Locator {
        return this.page.getByRole("dialog", {
            name: new RegExp(
                `${escapeRegExp(t("library.groupCreateTitle"))}|${escapeRegExp(t("library.groupEditTitle"))}`,
            ),
        });
    }

    groupNameInput(): Locator {
        return this.groupDrawer().getByLabel(t("library.groupName"));
    }

    groupDescriptionInput(): Locator {
        return this.groupDrawer().getByLabel(t("library.groupDescription"));
    }

    groupCreateButton(): Locator {
        return this.groupDrawer().getByRole("button", {
            name: t("library.groupCreate"),
            exact: true,
        });
    }

    groupCloseButton(): Locator {
        return this.groupDrawer().getByRole("button", { name: t("library.groupClose") });
    }

    async createGroup(name: string, description?: string): Promise<void> {
        await this.openAddMenu();
        await expect(this.addMenuItem(t("library.addEmptyGroup"))).toBeVisible({
            timeout: 15_000,
        });
        await this.addMenuItem(t("library.addEmptyGroup")).click();
        await expect(this.groupDrawer()).toBeVisible({ timeout: 15_000 });
        await this.groupNameInput().fill(name);
        if (description !== undefined) {
            await this.groupDescriptionInput().fill(description);
        }
        await this.groupCreateButton().click();
        await expect
            .poll(
                async () => {
                    const count = await this.groupDrawer().count();
                    if (count === 0) {
                        return true;
                    }
                    return !(await this.groupDrawer().first().isVisible());
                },
                { timeout: 30_000 },
            )
            .toBe(true);
    }

    newSnippetButton(): Locator {
        return this.page.getByRole("button", { name: t("library.newSnippet"), exact: true });
    }

    snippetDrawer(): Locator {
        return this.page.getByRole("dialog", {
            name: new RegExp(
                `${escapeRegExp(t("agentKnowledgeTab.snippetNewTitle"))}|${escapeRegExp(t("agentKnowledgeTab.snippetEditTitle"))}`,
            ),
        });
    }

    snippetTitleInput(): Locator {
        return this.snippetDrawer().getByLabel(t("agentKnowledgeTab.fieldTitle"));
    }

    snippetContentInput(): Locator {
        return this.snippetDrawer().getByLabel(t("agentKnowledgeTab.fieldContent"));
    }

    createSnippetButton(): Locator {
        return this.snippetDrawer().getByRole("button", {
            name: t("agentKnowledgeTab.snippetCreate"),
            exact: true,
        });
    }

    saveSnippetButton(): Locator {
        return this.snippetDrawer().getByRole("button", {
            name: t("library.saveChanges"),
            exact: true,
        });
    }

    async createSnippet(title: string, content: string): Promise<void> {
        await expect(this.newSnippetButton()).toBeVisible({ timeout: 30_000 });
        await this.newSnippetButton().click();
        await expect(this.snippetDrawer()).toBeVisible({ timeout: 15_000 });
        await this.snippetTitleInput().fill(title);
        await this.snippetContentInput().fill(content);
        await this.createSnippetButton().click();
        await expect(this.snippetDrawer()).toBeHidden({ timeout: 30_000 });
        await expect(this.page.getByText(title).first()).toBeVisible({ timeout: 30_000 });
    }

    snippetEditButton(title: string): Locator {
        return this.page.getByRole("button", {
            name: t("library.snippetEdit", { title }),
        });
    }

    snippetDeleteButton(title: string): Locator {
        return this.page.getByRole("button", {
            name: t("library.snippetDelete", { title }),
        });
    }

    async editSnippet(title: string, content: string): Promise<void> {
        await expect(this.snippetEditButton(title)).toBeVisible({ timeout: 30_000 });
        await this.snippetEditButton(title).click();
        await expect(this.snippetDrawer()).toBeVisible({ timeout: 15_000 });
        await expect
            .poll(() => this.snippetContentInput().inputValue(), { timeout: 15_000 })
            .not.toBe("");
        await this.snippetContentInput().fill(content);
        await this.saveSnippetButton().click();
        await expect(this.snippetDrawer()).toBeHidden({ timeout: 30_000 });
        await expect(this.page.getByText(content).first()).toBeVisible({ timeout: 30_000 });
    }

    deleteSnippetDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("library.deleteSnippetTitle") });
    }

    async deleteSnippet(title: string): Promise<void> {
        await expect(this.snippetDeleteButton(title)).toBeVisible({ timeout: 30_000 });
        await this.snippetDeleteButton(title).click();
        await expect(this.deleteSnippetDialog()).toBeVisible({ timeout: 15_000 });
        await this.deleteSnippetDialog()
            .getByRole("button", { name: t("library.deleteSnippetConfirm"), exact: true })
            .click();
        await expect(this.deleteSnippetDialog()).toBeHidden({ timeout: 30_000 });
        await expect(this.page.getByText(t("library.snippetDeletedNotice"))).toBeVisible({
            timeout: 30_000,
        });
    }

    searchGroupsInput(): Locator {
        return this.page.getByLabel(t("library.searchLabel"));
    }

    async selectGroupBySearch(name: string): Promise<void> {
        await expect(this.searchGroupsInput()).toBeVisible({ timeout: 30_000 });
        await this.searchGroupsInput().fill(name);
        await expect(this.page.getByRole("heading", { name, exact: true })).toBeVisible({
            timeout: 30_000,
        });
    }

    manageLinksButton(): Locator {
        return this.page.getByRole("button", { name: t("library.manageLinks") }).first();
    }

    linksDrawer(): Locator {
        return this.page.getByRole("dialog", { name: t("library.linksTitle") });
    }

    linksSwitch(agentName: string): Locator {
        return this.linksDrawer().getByRole("switch", {
            name: new RegExp(escapeRegExp(agentName)),
        });
    }

    linksSaveButton(): Locator {
        return this.linksDrawer().getByRole("button", {
            name: t("library.linksSave"),
            exact: true,
        });
    }

    async setGroupLink(agentName: string, linked: boolean): Promise<void> {
        await expect(this.manageLinksButton()).toBeVisible({ timeout: 30_000 });
        await this.manageLinksButton().click();
        await expect(this.linksDrawer()).toBeVisible({ timeout: 15_000 });
        const toggle = this.linksSwitch(agentName);
        await expect(toggle).toBeVisible({ timeout: 15_000 });
        if ((await toggle.isChecked()) !== linked) {
            await toggle.click();
        }
        await this.linksSaveButton().click();
        await expect(this.linksDrawer()).toBeHidden({ timeout: 30_000 });
        await expect(this.page.getByText(t("library.linksSaved"))).toBeVisible({
            timeout: 30_000,
        });
    }

    uploadDrawer(): Locator {
        return this.page.getByRole("dialog", { name: t("agentKnowledgeTab.uploadTitle") });
    }

    async uploadTextFile(name: string, content: string): Promise<void> {
        await this.openAddMenu();
        await expect(this.addMenuItem(t("library.addUpload"))).toBeVisible({ timeout: 15_000 });
        await this.addMenuItem(t("library.addUpload")).click();
        await expect(this.uploadDrawer()).toBeVisible({ timeout: 15_000 });
        await this.uploadDrawer()
            .getByLabel(t("agentKnowledgeTab.uploadDestination"))
            .selectOption("");
        await this.uploadDrawer()
            .locator('input[type="file"]')
            .setInputFiles({
                name,
                mimeType: "text/plain",
                buffer: Buffer.from(content, "utf8"),
            });
        await expect(
            this.uploadDrawer().getByText(
                t("agentKnowledgeTab.uploadReadyOne", { count: 1 }),
            ),
        ).toBeVisible({ timeout: 60_000 });
        await this.uploadDrawer()
            .getByRole("button", { name: t("agentKnowledgeTab.uploadDone"), exact: true })
            .click();
        await expect(this.uploadDrawer()).toBeHidden({ timeout: 15_000 });
    }

    technicalIndexTag(): Locator {
        return this.page.getByText(t("library.technicalIndex"), { exact: true });
    }

    reindexAllButton(): Locator {
        return this.page.getByRole("button", { name: t("library.reindexAll"), exact: true });
    }

    reindexDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("library.reindexTitle") });
    }

    reindexConfirmButton(): Locator {
        return this.reindexDialog().getByRole("button", {
            name: t("library.reindexConfirm"),
            exact: true,
        });
    }

    async reindexAll(): Promise<void> {
        await expect(this.reindexAllButton()).toBeVisible({ timeout: 30_000 });
        await this.reindexAllButton().click();
        await expect(this.reindexDialog()).toBeVisible({ timeout: 15_000 });
        await this.reindexConfirmButton().click();
        await expect(
            this.reindexDialog().getByText(t("library.reindexDone")),
        ).toBeVisible({ timeout: 120_000 });
        const template = t("library.reindexReport", {
            added: 0,
            changed: 0,
            unchanged: 0,
            removed: 0,
        });
        const pattern = new RegExp(
            escapeRegExp(template).replace(/0/g, "\\d+"),
        );
        await expect(this.reindexDialog().getByText(pattern)).toBeVisible({ timeout: 15_000 });
        await this.reindexDialog()
            .getByRole("button", { name: t("library.siteClose"), exact: true })
            .click();
        await expect(this.reindexDialog()).toBeHidden({ timeout: 15_000 });
    }
}
