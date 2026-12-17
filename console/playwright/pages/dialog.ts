import { expect, type Locator, type Page } from "@playwright/test";

export class DialogPage {
    readonly page: Page;

    constructor(page: Page) {
        this.page = page;
    }

    dialog(name: string): Locator {
        return this.page.getByRole("dialog", { name });
    }

    closeButton(name: string, closeLabel: string): Locator {
        return this.dialog(name).getByRole("button", { name: closeLabel });
    }

    async expectVisible(name: string, timeout = 15_000): Promise<void> {
        await expect(this.dialog(name)).toBeVisible({ timeout });
    }

    async close(name: string, closeLabel: string): Promise<void> {
        await this.closeButton(name, closeLabel).click();
        await expect(this.dialog(name)).toBeHidden({ timeout: 15_000 });
    }
}
