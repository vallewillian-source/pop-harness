import { expect, type Locator, type Page } from "@playwright/test";

export class DrawerPage {
    readonly page: Page;

    constructor(page: Page) {
        this.page = page;
    }

    drawer(title: string): Locator {
        return this.page.getByRole("dialog", { name: title });
    }

    closeButton(title: string, closeLabel: string): Locator {
        return this.drawer(title).getByRole("button", { name: closeLabel });
    }

    async expectVisible(title: string, timeout = 15_000): Promise<void> {
        await expect(this.drawer(title)).toBeVisible({ timeout });
    }

    async close(title: string, closeLabel: string): Promise<void> {
        await this.closeButton(title, closeLabel).click();
        await expect(this.drawer(title)).toBeHidden({ timeout: 15_000 });
    }
}
