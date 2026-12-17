import { expect, type Locator, type Page } from "@playwright/test";
import { t } from "../fixtures/i18n";

export class ConversationPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async goto(orgId: string, conversationId: string): Promise<void> {
        await this.page.goto(
            `${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/inbox/${encodeURIComponent(conversationId)}`,
        );
    }

    historyRegion(): Locator {
        return this.page.getByRole("log", { name: t("conversation.historyLabel") });
    }

    composer(): Locator {
        return this.page.getByRole("textbox", { name: t("conversation.composerLabel") });
    }

    sendButton(): Locator {
        return this.page.getByRole("button", { name: t("conversation.send") });
    }

    takeOverButton(): Locator {
        return this.page.getByRole("button", { name: t("conversation.takeover") });
    }

    handBackButton(): Locator {
        return this.page.getByRole("button", { name: t("conversation.handback") });
    }

    messageText(text: string): Locator {
        return this.historyRegion().getByText(text);
    }

    async send(text: string): Promise<void> {
        await this.composer().fill(text);
        await this.sendButton().click();
    }

    async expectMessageVisible(text: string, timeout = 30_000): Promise<void> {
        await expect(this.messageText(text)).toBeVisible({ timeout });
    }
}
