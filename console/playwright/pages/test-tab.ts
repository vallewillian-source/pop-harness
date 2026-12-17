import { expect, type Locator, type Page } from "@playwright/test";
import { t } from "../fixtures/i18n";
import { agentTabPath } from "./agent";

export class TestTabPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async goto(orgId: string, agentId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}${agentTabPath(orgId, agentId, "test")}`);
    }

    conversationList(): Locator {
        return this.page.getByLabel(t("agentTestTab.listLabel"));
    }

    newConversationButton(): Locator {
        return this.conversationList().getByRole("button", {
            name: t("agentTestTab.newConversation"),
        });
    }

    composer(): Locator {
        return this.page.getByRole("textbox", { name: t("agentTestTab.composerLabel") });
    }

    sendButton(): Locator {
        return this.page.getByRole("button", { name: t("agentTestTab.send") });
    }

    logRegion(): Locator {
        return this.page.getByRole("log", { name: t("testChat.logLabel") });
    }

    replyText(text: string): Locator {
        return this.logRegion().getByText(text);
    }

    async newConversation(): Promise<void> {
        await this.newConversationButton().click();
        await expect(this.composer()).toBeVisible({ timeout: 30_000 });
    }

    async sendMessage(text: string): Promise<void> {
        await this.composer().fill(text);
        await this.sendButton().click();
    }

    async expectReplyVisible(text: string, timeout = 30_000): Promise<void> {
        await expect(this.replyText(text)).toBeVisible({ timeout });
    }
}
