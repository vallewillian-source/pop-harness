import { expect, type Locator, type Page, type Response } from "@playwright/test";
import { t } from "../fixtures/i18n";
import { ConversationFlowPage, InboxFlowPage, TestTabFlowPage } from "./inbox-flow";

export class InboxOpsPage extends InboxFlowPage {
    override async goto(orgId: string): Promise<void> {
        await super.goto(orgId);
        await expect(this.listRegion()).toBeVisible({ timeout: 30_000 });
        if (!(await this.listSettled(4_000))) {
            await this.reloadSettled();
        }
    }

    async gotoWithReplay(orgId: string): Promise<void> {
        let replies = 0;
        const onResponse = (response: Response): void => {
            if (
                response.request().method() === "GET" &&
                response.url().includes(`/orgs/${encodeURIComponent(orgId)}/conversations?`) &&
                response.status() === 200
            ) {
                replies += 1;
            }
        };
        this.page.on("response", onResponse);
        try {
            await super.goto(orgId);
            await expect(this.listRegion()).toBeVisible({ timeout: 30_000 });
            await expect
                .poll(() => replies, { timeout: 10_000 })
                .toBeGreaterThanOrEqual(2);
            await expect(this.loadingSkeleton()).toBeHidden({ timeout: 30_000 });
        } finally {
            this.page.off("response", onResponse);
        }
    }

    loadingSkeleton(): Locator {
        return this.page.getByLabel(t("inbox.loadingLabel"), { exact: true });
    }

    async listSettled(timeout: number): Promise<boolean> {
        return this.loadingSkeleton()
            .waitFor({ state: "hidden", timeout })
            .then(() => true)
            .catch(() => false);
    }

    async reloadSettled(): Promise<void> {
        await this.page.reload();
        await expect(this.listRegion()).toBeVisible({ timeout: 30_000 });
        await expect(this.loadingSkeleton()).toBeHidden({ timeout: 30_000 });
    }

    async refetchList(): Promise<void> {
        const tabs = this.listRegion().getByRole("tab");
        await tabs.filter({ hasText: t("inbox.presetQueueShort") }).first().click();
        await tabs.filter({ hasText: t("inbox.presetAllShort") }).first().click();
    }

    async expectPreviewWithRefetch(
        previewText: string,
        expected: number,
        timeout = 30_000,
    ): Promise<void> {
        await expect
            .poll(
                async () => {
                    const count = await this.itemByPreview(previewText).count();
                    if (count === expected) {
                        return count;
                    }
                    await this.refetchList();
                    return await this.itemByPreview(previewText).count();
                },
                { timeout },
            )
            .toBe(expected);
    }

    async expectPreviewVisibleWithRefetch(text: string, timeout = 30_000): Promise<void> {
        await expect
            .poll(
                async () => {
                    if ((await this.preview(text).count()) > 0) {
                        return true;
                    }
                    await this.refetchList();
                    return (await this.preview(text).count()) > 0;
                },
                { timeout },
            )
            .toBe(true);
    }

    async expectEmptySearchWithRefetch(query: string, timeout = 30_000): Promise<void> {
        await expect
            .poll(
                async () => {
                    if ((await this.emptySearchText(query).count()) > 0) {
                        return true;
                    }
                    await this.refetchList();
                    return (await this.emptySearchText(query).count()) > 0;
                },
                { timeout },
            )
            .toBe(true);
    }

    async tabCount(shortLabel: string): Promise<number> {
        const text = (await this.scopeTab(shortLabel).textContent()) ?? "";
        const match = /(\d+)\s*$/.exec(text.trim());
        return match === null ? 0 : Number.parseInt(match[1] ?? "0", 10);
    }

    async expectTabCount(shortLabel: string, expected: number, timeout = 30_000): Promise<void> {
        await expect.poll(() => this.tabCount(shortLabel), { timeout }).toBe(expected);
    }

    async openScope(shortLabel: string, preserveState = false): Promise<void> {
        await this.scopeTab(shortLabel).click();
        if (preserveState) {
            if (!(await this.listSettled(4_000))) {
                const all = t("inbox.presetAllShort");
                const fallback = shortLabel === all ? t("inbox.presetQueueShort") : all;
                await this.scopeTab(fallback).click();
                await this.scopeTab(shortLabel).click();
                await expect(this.loadingSkeleton()).toBeHidden({ timeout: 30_000 });
            }
            return;
        }
        await this.reloadSettled();
    }

    searchField(): Locator {
        return this.listRegion().getByLabel(t("inbox.searchLabel"));
    }

    filtersButton(): Locator {
        return this.page.getByRole("button", { name: t("inbox.filters"), exact: true });
    }

    filterPanel(): Locator {
        return this.listRegion().getByRole("dialog", { name: t("inbox.filters") });
    }

    async closeFilterPanel(): Promise<void> {
        await this.page.keyboard.press("Escape");
        await expect(this.filterPanel()).toBeHidden({ timeout: 15_000 });
    }

    filterSelect(labelKey: Parameters<typeof t>[0]): Locator {
        return this.filterPanel().getByLabel(t(labelKey));
    }

    removeFilterButton(label: string): Locator {
        return this.listRegion().getByRole("button", {
            name: t("inbox.removeFilter", { label }),
        });
    }

    clearFiltersButton(): Locator {
        return this.listRegion().getByRole("button", { name: t("inbox.clearFilterShort") });
    }

    noResultsRegion(): Locator {
        return this.listRegion().getByRole("region", { name: t("inbox.emptyFilteredTitle") });
    }

    emptySearchText(query: string): Locator {
        return this.listRegion().getByText(t("inbox.emptyFilteredSearch", { query }));
    }

    closedTodayLink(count: number): Locator {
        return this.listRegion().getByRole("button", {
            name: t("inbox.closedToday", { count }),
        });
    }

    backToAllDepartmentsButton(): Locator {
        return this.page.getByRole("button", { name: t("inbox.backAllDepartments") });
    }

    departmentRailLink(name: string): Locator {
        return this.page.getByRole("link", { name });
    }

    async rightClickByPreview(previewText: string): Promise<void> {
        await expect.poll(() => this.itemByPreview(previewText).count(), { timeout: 15_000 }).toBe(1);
        await this.itemByPreview(previewText).first().click({ button: "right" });
    }

    contextMenu(): Locator {
        return this.page.getByRole("menu", { name: t("inbox.contextActions") });
    }

    contextMenuItem(label: string): Locator {
        return this.contextMenu().getByRole("menuitem", { name: label });
    }

    async expectContextMenuLabels(labels: string[]): Promise<void> {
        await expect(this.contextMenu()).toBeVisible({ timeout: 15_000 });
        const texts = await this.contextMenu()
            .getByRole("menuitem")
            .allTextContents();
        expect(texts.map((text) => text.trim()).sort()).toEqual([...labels].sort());
    }

    async expectNoContextMenu(): Promise<void> {
        await expect(this.contextMenu()).toHaveCount(0);
    }

    async pressEscape(): Promise<void> {
        await this.page.keyboard.press("Escape");
        await expect(this.contextMenu()).toBeHidden({ timeout: 15_000 });
    }
}

export class ConversationOpsPage extends ConversationFlowPage {
    moreActionsButton(): Locator {
        return this.page.getByRole("button", { name: t("conversation.moreActions") });
    }

    headerMenuItem(label: string): Locator {
        return this.page.getByRole("menuitem", { name: label });
    }

    closeConfirmDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("conversation.closeConfirmTitle") });
    }

    async closeConversation(): Promise<void> {
        await this.moreActionsButton().click();
        await this.headerMenuItem(t("conversation.close")).click();
        await expect(this.closeConfirmDialog()).toBeVisible({ timeout: 15_000 });
        await this.closeConfirmDialog()
            .getByRole("button", { name: t("conversation.close"), exact: true })
            .click();
        await expect(this.closedStrip()).toBeVisible({ timeout: 30_000 });
    }

    closedStrip(): Locator {
        return this.page.getByRole("status").filter({ hasText: t("conversation.stripClosedTitle") });
    }

    reopenButton(): Locator {
        return this.page.getByRole("button", { name: t("conversation.reopen"), exact: true });
    }

    sendAndReopenButton(): Locator {
        return this.page.getByRole("button", { name: t("conversation.sendAndReopen") });
    }

    reopenedAnnouncement(): Locator {
        return this.page.getByRole("status").filter({ hasText: t("conversation.reopenedAnnouncement") });
    }

    reopenHint(): Locator {
        return this.page.getByText(t("conversation.composerReopenHint"));
    }
}

export class AssignDialogPage {
    readonly page: Page;

    constructor(page: Page) {
        this.page = page;
    }

    dialog(): Locator {
        return this.page.getByRole("dialog", { name: t("conversation.assignTitle") });
    }

    responsibleSelect(): Locator {
        return this.dialog().getByLabel(t("conversation.assignResponsible"));
    }

    confirmButton(): Locator {
        return this.dialog().getByRole("button", { name: t("conversation.confirmAction") });
    }

    async assignTo(actorId: string): Promise<void> {
        await expect(this.dialog()).toBeVisible({ timeout: 15_000 });
        await expect
            .poll(
                async () =>
                    (await this.responsibleSelect().locator("option").allTextContents()).some(
                        (text) => text.trim() === actorId,
                    ),
                { timeout: 30_000 },
            )
            .toBe(true);
        await this.responsibleSelect().selectOption({ value: actorId });
        await this.confirmButton().click();
        await expect(this.dialog()).toBeHidden({ timeout: 30_000 });
    }

    async unassign(): Promise<void> {
        await expect(this.dialog()).toBeVisible({ timeout: 15_000 });
        await this.responsibleSelect().selectOption({ value: "" });
        await this.confirmButton().click();
        await expect(this.dialog()).toBeHidden({ timeout: 30_000 });
    }
}

export class InviteRailPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    inviteButton(departmentName: string): Locator {
        return this.page.getByRole("button", { name: departmentName });
    }

    dialog(departmentName: string): Locator {
        return this.page.getByRole("dialog", {
            name: t("navigation.departmentInviteTitle", { name: departmentName }),
        });
    }

    async openInvite(departmentName: string): Promise<void> {
        await expect(this.inviteButton(departmentName)).toBeVisible({ timeout: 30_000 });
        await this.inviteButton(departmentName).click();
        await expect(this.dialog(departmentName)).toBeVisible({ timeout: 15_000 });
        await expect(
            this.dialog(departmentName).getByText(
                t("navigation.departmentInviteDescription", { name: departmentName }),
            ),
        ).toBeVisible({ timeout: 15_000 });
    }

    async accept(departmentName: string): Promise<void> {
        await this.dialog(departmentName)
            .getByRole("button", { name: t("navigation.departmentInviteAccept"), exact: true })
            .click();
        await expect(this.dialog(departmentName)).toBeHidden({ timeout: 30_000 });
    }

    async decline(departmentName: string): Promise<void> {
        await this.dialog(departmentName)
            .getByRole("button", { name: t("navigation.departmentInviteDecline"), exact: true })
            .click();
        await expect(this.dialog(departmentName)).toBeHidden({ timeout: 30_000 });
    }
}

export class TestTabOpsPage extends TestTabFlowPage {
    override sendButton(): Locator {
        return this.page.getByRole("button", { name: t("agentTestTab.send"), exact: true });
    }

    reopenedNotice(): Locator {
        return this.page.getByText(t("testChat.reopenedNotice"));
    }
}
