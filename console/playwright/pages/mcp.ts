import { expect, type Locator, type Page } from "@playwright/test";
import { t } from "../fixtures/i18n";

export class McpPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async gotoMcp(orgId: string): Promise<void> {
        await this.page.goto(
            `${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/empresa/mcp`,
        );
    }

    title(): Locator {
        return this.page.getByRole("heading", { name: t("company.mcpTitle") });
    }

    enableSwitch(): Locator {
        return this.page.getByRole("switch", { name: t("company.mcpEnableLabel") });
    }

    saveButton(): Locator {
        return this.page.getByRole("button", { name: t("company.mcpSave"), exact: true });
    }

    savedNotice(): Locator {
        return this.page.getByText(t("company.mcpSaved"), { exact: true });
    }

    newKeyButton(): Locator {
        return this.page
            .getByRole("button", { name: t("company.mcpKeysNew"), exact: true })
            .first();
    }

    createDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("company.mcpKeysCreateTitle") });
    }

    keyNameInput(): Locator {
        return this.createDialog().getByLabel(t("company.mcpKeysCreateName"));
    }

    levelRadio(level: "read" | "write" | "admin"): Locator {
        const key =
            level === "read"
                ? "company.mcpLevelRead"
                : level === "write"
                  ? "company.mcpLevelWrite"
                  : "company.mcpLevelAdmin";
        return this.createDialog().getByRole("radio", { name: t(key) });
    }

    createKeyButton(): Locator {
        return this.createDialog().getByRole("button", {
            name: t("company.mcpKeysCreateAction"),
            exact: true,
        });
    }

    revealDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("company.mcpKeysCreatedTitle") });
    }

    secretCode(): Locator {
        return this.revealDialog().locator("code").first();
    }

    copySetupButton(): Locator {
        return this.revealDialog().getByRole("button", {
            name: t("company.mcpKeysCopyWithKey"),
            exact: true,
        });
    }

    storedButton(): Locator {
        return this.revealDialog().getByRole("button", {
            name: t("company.mcpKeysIStoredIt"),
            exact: true,
        });
    }

    activitySection(): Locator {
        return this.page.getByRole("heading", { name: t("company.mcpActivityTitle") });
    }

    activityRefreshButton(): Locator {
        return this.page.getByRole("button", {
            name: t("company.mcpActivityRefresh"),
            exact: true,
        });
    }

    async expectLoaded(): Promise<void> {
        await expect(this.title()).toBeVisible({ timeout: 30_000 });
        await expect(this.enableSwitch()).toBeVisible({ timeout: 30_000 });
    }

    async enableAndSave(): Promise<void> {
        await this.enableSwitch().click();
        await expect(this.saveButton()).toBeEnabled({ timeout: 15_000 });
        await this.saveButton().click();
        await expect(this.savedNotice()).toBeVisible({ timeout: 30_000 });
    }

    async createReadKey(label: string): Promise<string> {
        await this.newKeyButton().click();
        await expect(this.createDialog()).toBeVisible({ timeout: 15_000 });
        await this.keyNameInput().fill(label);
        await this.levelRadio("read").click();
        await this.createKeyButton().click();
        await expect(this.revealDialog()).toBeVisible({ timeout: 30_000 });
        const secret = (await this.secretCode().textContent())?.trim() ?? "";
        expect(secret).not.toBe("");
        await this.copySetupButton().click();
        await this.storedButton().click();
        await expect(this.revealDialog()).toBeHidden({ timeout: 15_000 });
        return secret;
    }
}
