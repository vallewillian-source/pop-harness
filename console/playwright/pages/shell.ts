import { expect, type Locator, type Page } from "@playwright/test";
import { t, type Tx } from "../fixtures/i18n";

function escapeRegExp(value: string): string {
    return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export class ShellPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async gotoOrg(orgId: string, section = "inicio"): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/${section}`);
    }

    accountButton(): Locator {
        return this.page.getByRole("button", { name: new RegExp(escapeRegExp(t("shell.accountMenuLabel"))) });
    }

    accountButtonFor(name: string): Locator {
        return this.page.getByRole("button", { name: new RegExp(escapeRegExp(name)) });
    }

    accountMenu(): Locator {
        return this.page.getByRole("menu", { name: t("shell.accountMenuLabel") });
    }

    menuItem(label: string): Locator {
        return this.accountMenu().getByRole("menuitem", { name: label });
    }

    async openAccountMenu(): Promise<void> {
        await this.accountButton().click();
        await expect(this.accountMenu()).toBeVisible({ timeout: 15_000 });
    }

    navLink(key: Tx): Locator {
        return this.page.getByRole("link", { name: t(key) });
    }

    orgSwitcherButton(orgName: string): Locator {
        return this.page.getByRole("button", {
            name: t("navigation.organizationSwitcher", { name: orgName }),
        });
    }

    searchButton(): Locator {
        return this.page.getByRole("button", { name: t("shell.searchLabel") });
    }

    railToggleButton(expanded: boolean): Locator {
        return this.page.getByRole("button", {
            name: t(expanded ? "navigation.collapsePanel" : "navigation.expandPanel"),
        });
    }
}
