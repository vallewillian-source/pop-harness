import { expect, type Locator } from "@playwright/test";
import { t } from "../fixtures/i18n";
import { ConversationFlowPage } from "./inbox-flow";

function escapeRegExp(value: string): string {
    return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export class WhatsappConversationPage extends ConversationFlowPage {
    override messageText(text: string): Locator {
        return this.historyRegion().getByText(text, { exact: true });
    }

    messageItem(text: string): Locator {
        return this.historyRegion()
            .locator("li")
            .filter({ has: this.page.getByText(text, { exact: true }) });
    }

    reactTrigger(text: string): Locator {
        const template = t("conversation.reactions.triggerLabel", { author: "@@" });
        const pattern = new RegExp(`^${escapeRegExp(template).replace("@@", ".+")}$`);
        return this.messageItem(text).getByRole("button", { name: pattern });
    }

    quickBar(): Locator {
        return this.page.getByRole("toolbar", { name: t("conversation.reactions.quickBar") });
    }

    quickEmoji(emoji: string): Locator {
        return this.quickBar().getByRole("button", { name: emoji, exact: true });
    }

    reactionPill(text: string, emoji: string, count: number): Locator {
        const pattern = new RegExp(
            `${count} reactions: ${escapeRegExp(emoji)} ${count}\\. Open reactions`,
        );
        return this.messageItem(text).getByRole("button", { name: pattern });
    }

    anyReactionPill(text: string): Locator {
        return this.messageItem(text).getByRole("button", { name: /reactions:.*Open reactions/ });
    }

    emojiButton(): Locator {
        return this.page.getByRole("button", { name: t("conversation.emojiButton") });
    }

    emojiSearch(): Locator {
        return this.page.getByRole("searchbox", { name: t("conversation.emojiSearchLabel") });
    }

    emojiOption(label: string): Locator {
        return this.page.getByRole("button", { name: label, exact: true });
    }

    recentEmojiGroup(): Locator {
        return this.page.getByRole("group", { name: t("conversation.emojiRecents") });
    }

    emojiCloseButton(): Locator {
        return this.page.getByRole("button", { name: t("conversation.emojiClose") });
    }

    attachButton(): Locator {
        return this.page.getByRole("button", { name: t("conversation.attachFile") });
    }

    fileInput(): Locator {
        return this.page.locator('input[type="file"]');
    }

    queueGroup(): Locator {
        return this.page.getByRole("group", { name: t("conversation.files.queueLabel") });
    }

    imagePreviewButton(name: string): Locator {
        return this.historyRegion().getByRole("button", {
            name: t("conversation.files.imagePreviewLabel", { name }),
        });
    }

    imagePreviewDialog(name: string): Locator {
        return this.page.getByRole("dialog", {
            name: t("conversation.files.imagePreviewDialog", { name }),
        });
    }

    imagePreviewClose(name: string): Locator {
        return this.page.getByRole("button", {
            name: t("conversation.files.imagePreviewClose", { name }),
        });
    }

    async openEmojiPicker(): Promise<void> {
        await this.emojiButton().click();
        await expect(this.emojiSearch()).toBeVisible({ timeout: 30_000 });
    }

    async insertEmojiBySearch(query: string, label: string): Promise<void> {
        await this.openEmojiPicker();
        await this.emojiSearch().fill(query);
        await this.emojiOption(label).click();
        await expect(this.emojiSearch()).toBeHidden({ timeout: 15_000 });
    }

    async openReactions(text: string): Promise<void> {
        await expect(this.reactTrigger(text)).not.toHaveAttribute("aria-disabled", "true", {
            timeout: 30_000,
        });
        await this.reactTrigger(text).click();
        await expect(this.quickBar()).toBeVisible({ timeout: 15_000 });
    }

    async chooseQuickReaction(emoji: string): Promise<void> {
        await this.quickEmoji(emoji).click();
        await expect(this.quickBar()).toBeHidden({ timeout: 15_000 });
    }

    async expectPill(text: string, emoji: string, count: number, timeout = 30_000): Promise<void> {
        await expect(this.reactionPill(text, emoji, count)).toBeVisible({ timeout });
    }

    async expectNoPill(text: string, timeout = 30_000): Promise<void> {
        await expect
            .poll(() => this.anyReactionPill(text).count(), { timeout })
            .toBe(0);
    }

    async expectQuickBarInViewport(): Promise<void> {
        const box = await this.quickBar().boundingBox();
        const viewport = this.page.viewportSize();
        expect(box).not.toBeNull();
        expect(viewport).not.toBeNull();
        if (box === null || viewport === null) {
            return;
        }
        expect(box.x).toBeGreaterThanOrEqual(0);
        expect(box.y).toBeGreaterThanOrEqual(0);
        expect(box.x + box.width).toBeLessThanOrEqual(viewport.width);
        expect(box.y + box.height).toBeLessThanOrEqual(viewport.height);
    }
}
