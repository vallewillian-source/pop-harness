import { expect, type Locator, type Page } from "@playwright/test";
import { t } from "../fixtures/i18n";

export class InboxPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async goto(orgId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/inbox`);
    }

    listRegion(): Locator {
        return this.page.getByRole("complementary", { name: t("inbox.workspaceListRegion") });
    }

    conversationLink(contactName: string): Locator {
        return this.page.getByRole("link", {
            name: t("inbox.openConversation", { name: contactName }),
        });
    }

    searchInput(): Locator {
        return this.listRegion().getByLabel(t("inbox.searchLabel"));
    }

    preview(text: string): Locator {
        return this.listRegion().getByText(text);
    }

    async expectPreviewVisible(text: string, timeout = 30_000): Promise<void> {
        await expect(this.preview(text)).toBeVisible({ timeout });
    }

    async openConversation(contactName: string): Promise<void> {
        await this.conversationLink(contactName).click();
    }
}
