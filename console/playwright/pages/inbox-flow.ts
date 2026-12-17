import { expect, type Locator, type Page } from "@playwright/test";
import { t } from "../fixtures/i18n";
import { ConversationPage } from "./conversation";
import { InboxPage } from "./inbox";
import { ShellPage } from "./shell";
import { TestTabPage } from "./test-tab";

export class InboxFlowPage extends InboxPage {
    navBadgeLink(): Locator {
        return new ShellPage(this.page, this.baseUrl).navLink("shell.navInbox");
    }

    async navBadgeCount(): Promise<number> {
        const text = (await this.navBadgeLink().textContent()) ?? "";
        const match = /(\d+)\s*$/.exec(text.trim());
        return match === null ? 0 : Number.parseInt(match[1] ?? "0", 10);
    }

    scopeTab(label: string): Locator {
        return this.listRegion().getByRole("tab", { name: label });
    }

    mineTab(): Locator {
        return this.scopeTab(t("inbox.presetMineShort"));
    }

    queueTab(): Locator {
        return this.scopeTab(t("inbox.presetQueueShort"));
    }

    itemByPreview(previewText: string): Locator {
        return this.conversationLink("?").filter({ hasText: previewText });
    }

    groupRegion(titleKey: Parameters<typeof t>[0]): Locator {
        return this.listRegion().getByRole("region", { name: t(titleKey) });
    }

    async openByPreview(previewText: string): Promise<void> {
        await expect.poll(() => this.itemByPreview(previewText).count(), { timeout: 15_000 }).toBe(1);
        await this.itemByPreview(previewText).first().click();
    }
}

export class ConversationFlowPage extends ConversationPage {
    override historyRegion(): Locator {
        return this.page.getByRole("list", { name: t("conversation.historyLabel") });
    }

    takeOverNowButton(): Locator {
        return this.page.getByRole("button", { name: t("conversation.stripQueuedAction") });
    }

    async takeOver(): Promise<void> {
        await this.takeOverNowButton().click();
        await expect(
            this.page.getByRole("status").filter({ hasText: t("conversation.stripHumanTitle") }),
        ).toBeVisible({ timeout: 30_000 });
    }

    stripHumanTitle(): Locator {
        return this.page
            .getByRole("status")
            .filter({ hasText: t("conversation.stripHumanTitle") });
    }

    stripAiTitle(agentName: string): Locator {
        return this.page
            .getByRole("status")
            .filter({ hasText: t("conversation.stripAiTitle", { agent: agentName }) });
    }

    handBackToAiButton(): Locator {
        return this.page.getByRole("button", { name: t("conversation.stripHumanAction") });
    }

    async handBack(): Promise<void> {
        await this.handBackToAiButton().click();
        await expect(
            this.page.getByRole("heading", { name: t("conversation.handbackConfirmTitle") }),
        ).toBeVisible({ timeout: 15_000 });
        await this.page
            .getByRole("button", { name: t("conversation.handback"), exact: true })
            .click();
    }

    rightPanelRegion(): Locator {
        return this.page.getByRole("complementary", { name: t("inbox.workspacePanelRegion") });
    }

    panelHeading(titleKey: Parameters<typeof t>[0]): Locator {
        return this.rightPanelRegion().getByRole("heading", { name: t(titleKey) });
    }
}

export class TestTabFlowPage extends TestTabPage {
    transferredBanner(): Locator {
        return this.page.getByText(t("testChat.transferredTitle"));
    }

    reopenButton(): Locator {
        return this.page.getByRole("button", { name: t("agentTestTab.reopen") });
    }

    whyButton(): Locator {
        return this.logRegion().getByRole("button", { name: t("agentTestTab.why") });
    }

    whyDrawerTitle(): Locator {
        return this.page.getByRole("heading", { name: t("agentTestTab.whyTitle") });
    }

    async expectTransferred(timeout = 30_000): Promise<void> {
        await expect(this.transferredBanner()).toBeVisible({ timeout });
    }

    olderConversationButton(): Locator {
        return this.conversationList().getByRole("button").nth(2);
    }
}

export async function expectBadgeAbove(page: Page, baseUrl: string, baseline: number): Promise<void> {
    await expect
        .poll(() => new InboxFlowPage(page, baseUrl).navBadgeCount(), { timeout: 30_000 })
        .toBeGreaterThan(baseline);
}
