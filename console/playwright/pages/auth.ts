import { expect, type Locator, type Page } from "@playwright/test";
import { t } from "../fixtures/i18n";

export class TokenLoginPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async goto(): Promise<void> {
        await this.page.goto(`${this.baseUrl}/login/token`);
    }

    title(): Locator {
        return this.page.getByRole("heading", { name: t("login.tokenScreenTitle") });
    }

    tokenInput(): Locator {
        return this.page.getByLabel(t("login.tokenInstallLabel"));
    }

    submitButton(): Locator {
        return this.page.getByRole("button", { name: t("login.tokenSubmit") });
    }

    fieldError(text: string): Locator {
        return this.page.getByText(text);
    }

    expiredNotice(): Locator {
        return this.page.getByText(t("login.expiredBody"));
    }

    async submit(token: string): Promise<void> {
        await this.tokenInput().fill(token);
        await this.submitButton().click();
    }

    async expectInvalidTokenVisible(timeout = 15_000): Promise<void> {
        await expect(this.fieldError(t("login.invalidToken"))).toBeVisible({ timeout });
    }
}
