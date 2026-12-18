import { expect, type Locator, type Page } from "@playwright/test";
import { t } from "../fixtures/i18n";
import { AgentPage, agentTabPath } from "./agent";

export class ConsoleAssistantPage extends AgentPage {
    constructor(page: Page, baseUrl: string) {
        super(page, baseUrl);
    }

    async gotoInstructions(orgId: string, agentId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}${agentTabPath(orgId, agentId, "speech")}`);
    }

    panel(): Locator {
        return this.page.getByRole("complementary", { name: t("assistant.panelLabel") });
    }

    openToggle(): Locator {
        return this.page.getByRole("button", { name: t("shell.navAssistant"), exact: true });
    }

    async openPanel(): Promise<void> {
        await this.openToggle().click();
        await expect(this.panel()).toBeVisible({ timeout: 30_000 });
        await expect(this.composer()).toBeEnabled({ timeout: 30_000 });
    }

    composer(): Locator {
        return this.panel().getByRole("textbox", { name: t("assistant.composerLabel") });
    }

    sendButton(): Locator {
        return this.panel().getByRole("button", { name: t("assistant.send"), exact: true });
    }

    threadLog(): Locator {
        return this.panel().getByRole("log", { name: t("assistant.headerTitle") });
    }

    newConversationButton(): Locator {
        return this.panel().getByRole("button", {
            name: t("assistant.newConversation"),
            exact: true,
        });
    }

    emptyState(): Locator {
        return this.panel().getByText(t("assistant.emptyTitle"), { exact: true });
    }

    async sendMessage(text: string): Promise<void> {
        await this.composer().fill(text);
        await this.sendButton().click();
    }

    answerHeading(text: string): Locator {
        return this.threadLog().getByRole("heading", { name: text });
    }

    historyToggle(): Locator {
        return this.panel().getByRole("button", { name: t("assistant.history"), exact: true });
    }

    returnToChatButton(): Locator {
        return this.panel().getByRole("button", { name: t("assistant.returnToChat") });
    }

    historyItem(title: string): Locator {
        return this.panel().getByRole("button").filter({ hasText: title });
    }

    async openHistory(): Promise<void> {
        await this.historyToggle().click();
        await expect(
            this.panel().getByText(t("assistant.historyTitle"), { exact: true }),
        ).toBeVisible({ timeout: 30_000 });
    }

    trayReadyOne(): Locator {
        return this.panel().getByText(t("assistant.trayReadyOne"), { exact: true });
    }

    approveAllButton(): Locator {
        return this.panel().getByRole("button", { name: t("assistant.trayApproveAll") });
    }

    appliedOne(): Locator {
        return this.panel().getByText(t("assistant.appliedOne"), { exact: true });
    }

    traySection(): Locator {
        return this.panel().getByRole("region", { name: t("assistant.trayTitle") });
    }

    greetingField(): Locator {
        return this.page.getByLabel(t("agentSpeech.doesLabel"), { exact: true });
    }

    saveButton(): Locator {
        return this.page.getByRole("button", { name: t("agentHeader.saveSubmit") }).first();
    }

    savedNotice(version: number): Locator {
        return this.page.getByText(t("agentHeader.saveVersion", { version }));
    }

    discardButton(): Locator {
        return this.page
            .getByRole("button", { name: t("agentHeader.saveDiscard"), exact: true })
            .first();
    }
}
