import { expect, type Locator, type Page } from "@playwright/test";
import { t } from "../fixtures/i18n";

function escapeRegExp(value: string): string {
    return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export class InternalChatPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async gotoList(orgId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/inbox/internal`);
        await expect(this.searchInput()).toBeVisible({ timeout: 30_000 });
    }

    async gotoConversation(orgId: string, conversationId: string): Promise<void> {
        await this.page.goto(
            `${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/inbox/internal/${encodeURIComponent(conversationId)}`,
        );
    }

    async gotoPersonalLine(orgId: string, conversationId: string): Promise<void> {
        await this.page.goto(
            `${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/inbox/internal/line/${encodeURIComponent(conversationId)}`,
        );
    }

    personalRow(conversationId: string): Locator {
        return this.page.locator(
            `li.poph-conv-item[data-conversation-id="${conversationId}"]`,
        );
    }

    personalRowLink(conversationId: string): Locator {
        return this.personalRow(conversationId).locator("a.poph-conv-item__row");
    }

    backLink(): Locator {
        return this.page.getByRole("link", { name: t("conversation.backToInbox") });
    }

    searchInput(): Locator {
        return this.page.getByLabel(t("internal.searchLabel"));
    }

    newConversationButton(): Locator {
        return this.page
            .getByRole("button", { name: t("internal.newConversation") })
            .and(this.page.locator("button.poph-inbox-head__new"));
    }

    newGroupButton(): Locator {
        return this.page
            .getByRole("button", { name: t("internal.newGroup") })
            .and(this.page.locator("button.poph-inbox-head__new"));
    }

    activeContactDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("activeContact.title") });
    }

    activeContactTarget(): Locator {
        return this.activeContactDialog().getByRole("combobox", {
            name: t("activeContact.fieldTarget"),
        });
    }

    colleagueOption(name: string): Locator {
        return this.activeContactDialog().getByRole("option", {
            name: new RegExp(escapeRegExp(name)),
        });
    }

    async chooseColleague(name: string): Promise<void> {
        await this.activeContactTarget().click();
        const option = this.colleagueOption(name);
        await expect(option).toBeVisible({ timeout: 15_000 });
        await option.click();
        await expect(
            this.activeContactDialog().getByRole("button", { name: t("activeContact.change") }),
        ).toBeVisible({ timeout: 15_000 });
    }

    openColleagueChatButton(): Locator {
        return this.activeContactDialog().getByRole("button", {
            name: t("activeContact.colleagueOpen"),
        });
    }

    async openColleagueChat(name: string): Promise<void> {
        await this.chooseColleague(name);
        await this.openColleagueChatButton().click();
    }

    conversationLink(title: string): Locator {
        return this.page.getByRole("link", { name: new RegExp(escapeRegExp(title)) });
    }

    unreadChip(title: string): Locator {
        return this.conversationLink(title).locator(".poph-conv-item__unread");
    }

    async expectUnread(title: string, count: number): Promise<void> {
        await expect
            .poll(
                async () => {
                    const chip = this.unreadChip(title);
                    if ((await chip.count()) === 0) return "";
                    return (await chip.first().innerText()).trim();
                },
                { timeout: 30_000 },
            )
            .toBe(String(count));
    }

    async expectNoUnread(title: string): Promise<void> {
        await expect
            .poll(() => this.unreadChip(title).count(), { timeout: 15_000 })
            .toBe(0);
    }

    async openConversation(title: string): Promise<void> {
        await this.conversationLink(title).click();
        await expect(this.threadHeading(title)).toBeVisible({ timeout: 30_000 });
    }

    threadHeading(title: string): Locator {
        return this.page.getByRole("heading", { name: title });
    }

    timeline(): Locator {
        return this.page.getByRole("list", { name: t("internal.composerLabel") });
    }

    messageText(text: string): Locator {
        return this.timeline().getByText(text);
    }

    async expectMessageVisible(text: string, timeout = 30_000): Promise<void> {
        await expect(this.messageText(text)).toBeVisible({ timeout });
    }

    async expectAttachmentVisible(name: string, timeout = 30_000): Promise<void> {
        await expect(this.timeline().getByText(name, { exact: true })).toBeVisible({ timeout });
    }

    participantsCountText(title: string, count: number): Locator {
        return this.page
            .getByRole("region", { name: title })
            .getByText(t("internal.participantsCountMany", { count }));
    }

    async expectSystemVisible(text: string, timeout = 30_000): Promise<void> {
        await expect(this.timeline().getByText(text)).toBeVisible({ timeout });
    }

    divider(count: number): Locator {
        return this.page.getByText(t("internal.unreadDivider", { count }));
    }

    async expectDividerVisible(count: number): Promise<void> {
        await expect(this.divider(count)).toBeVisible({ timeout: 30_000 });
    }

    composer(): Locator {
        return this.page.getByRole("textbox", { name: t("internal.composerLabel") });
    }

    sendButton(): Locator {
        return this.page.getByRole("button", { name: t("conversation.send") });
    }

    async sendMessage(text: string): Promise<void> {
        await this.composer().fill(text);
        await this.sendButton().click();
    }

    async attachPng(name: string, buffer: Buffer): Promise<void> {
        await this.page.locator('input[type="file"]').setInputFiles({
            name,
            mimeType: "image/png",
            buffer,
        });
        await this.sendButton().click();
    }

    participantsButton(): Locator {
        return this.page.getByRole("button", { name: t("internal.participantsButton") });
    }

    unavailableTitle(): Locator {
        return this.page.getByText(t("internal.notFoundTitle"));
    }

    async expectUnavailable(): Promise<void> {
        await expect(this.unavailableTitle()).toBeVisible({ timeout: 30_000 });
    }

    newConversationModal(): Locator {
        return this.page
            .getByRole("dialog")
            .filter({ hasText: t("internal.modalTitle") });
    }

    async openNewConversation(): Promise<void> {
        await this.newConversationButton().click();
        await expect(this.activeContactDialog()).toBeVisible({ timeout: 15_000 });
        await expect(this.activeContactTarget()).toBeVisible({ timeout: 15_000 });
    }

    async openNewGroup(): Promise<void> {
        await this.newGroupButton().click();
        await expect(this.newConversationModal()).toBeVisible({ timeout: 15_000 });
    }

    directTypeButton(): Locator {
        return this.newConversationModal().getByRole("button", {
            name: t("internal.typeDirect"),
        });
    }

    groupTypeButton(): Locator {
        return this.newConversationModal().getByRole("button", {
            name: t("internal.typeGroup"),
        });
    }

    groupNameInput(): Locator {
        return this.newConversationModal().getByLabel(t("internal.groupNameLabel"));
    }

    colleagueRadio(name: string): Locator {
        return this.newConversationModal().getByRole("radio", { name });
    }

    colleagueCheckbox(name: string): Locator {
        return this.newConversationModal().getByRole("checkbox", { name });
    }

    startConversationButton(): Locator {
        return this.newConversationModal().getByRole("button", {
            name: t("internal.startConversation"),
        });
    }

    participantsDrawer(): Locator {
        return this.page
            .getByRole("dialog")
            .filter({ hasText: t("internal.addParticipantLabel") });
    }

    async openParticipantsDrawer(): Promise<void> {
        await this.participantsButton().click();
        await expect(this.participantsDrawer()).toBeVisible({ timeout: 15_000 });
    }

    async closeParticipantsDrawer(): Promise<void> {
        await this.page.keyboard.press("Escape");
        await expect(this.participantsDrawer()).toBeHidden({ timeout: 15_000 });
    }

    addColleagueSelect(): Locator {
        return this.participantsDrawer().getByLabel(t("internal.addParticipantLabel"));
    }

    addParticipantButton(): Locator {
        return this.participantsDrawer().getByRole("button", {
            name: t("internal.addParticipant"),
        });
    }

    async addColleague(name: string): Promise<void> {
        await this.addColleagueSelect().selectOption({ label: name });
        await this.addParticipantButton().click();
    }

    participantRow(name: string): Locator {
        return this.participantsDrawer().locator("li").filter({ hasText: name });
    }

    removeButtonFor(name: string): Locator {
        return this.participantRow(name).getByRole("button", {
            name: t("internal.removeParticipant"),
        });
    }

    confirmDialog(titleFragment: string): Locator {
        return this.page.getByRole("dialog").filter({ hasText: titleFragment });
    }

    async removeColleague(name: string): Promise<void> {
        await this.removeButtonFor(name).click();
        const dialog = this.confirmDialog(t("internal.removeConfirmTitle", { name }));
        await expect(dialog).toBeVisible({ timeout: 15_000 });
        await dialog
            .getByRole("button", { name: t("internal.removeParticipant") })
            .click();
    }

    leaveButton(): Locator {
        return this.participantsDrawer().getByRole("button", { name: t("internal.leave") });
    }

    async leaveGroup(title: string): Promise<void> {
        await this.leaveButton().click();
        const dialog = this.confirmDialog(t("internal.leaveConfirmTitle", { name: title }));
        await expect(dialog).toBeVisible({ timeout: 15_000 });
        await dialog.getByRole("button", { name: t("internal.leave") }).click();
    }
}
