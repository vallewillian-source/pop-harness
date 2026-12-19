import { expect, type Locator, type Page } from "@playwright/test";
import { t } from "../fixtures/i18n";

export class TeamPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async goto(orgId: string, timeout = 30_000): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/users`);
        await expect
            .poll(() => this.page.url(), { timeout })
            .toMatch(new RegExp(`/orgs/${orgId}/(?:users|usuarios)$`));
        await expect(
            this.page.getByRole("heading", { name: t("shell.navTeam"), exact: true }),
        ).toBeVisible({ timeout });
        await expect(
            this.page.getByRole("heading", { name: new RegExp(`^${t("directoryCompany.title")}`) }),
        ).toBeVisible({ timeout });
    }

    async isMobileLayout(): Promise<boolean> {
        return this.page.evaluate(() => window.matchMedia("(max-width: 768px)").matches);
    }

    personContainer(email: string): Locator {
        return this.page.locator("tr, .poph-co-access-card").filter({ hasText: email }).first();
    }

    personNameRow(name: string): Locator {
        return this.personContainerByText(name);
    }

    personContainerByText(text: string): Locator {
        return this.page.locator("tr, .poph-co-access-card").filter({ hasText: text }).first();
    }

    editButton(email: string): Locator {
        return this.personContainer(email).getByRole("button", {
            name: t("directoryCompany.editRoles"),
            exact: true,
        });
    }

    actionsButton(name: string): Locator {
        return this.page.getByRole("button", {
            name: t("directoryCompany.personActions", { name }),
            exact: true,
        });
    }

    actionsButtonIn(email: string, name: string): Locator {
        return this.personContainer(email).getByRole("button", {
            name: t("directoryCompany.personActions", { name }),
            exact: true,
        });
    }

    menu(name: string): Locator {
        return this.page.getByRole("menu", {
            name: t("directoryCompany.personActions", { name }),
            exact: true,
        });
    }

    async openActions(email: string, name: string, timeout = 15_000): Promise<Locator> {
        const trigger = this.actionsButtonIn(email, name);
        await expect(trigger).toBeVisible({ timeout });
        await trigger.click();
        const menu = this.menu(name);
        await expect(menu).toBeVisible({ timeout });
        return menu;
    }

    async clickMenuItem(menu: Locator, label: string, timeout = 15_000): Promise<void> {
        await expect(menu.getByRole("menuitem", { name: label, exact: true })).toBeVisible({
            timeout,
        });
        await menu.getByRole("menuitem", { name: label, exact: true }).click();
    }

    memberChannelsDialog(name: string): Locator {
        return this.page.getByRole("dialog", {
            name: t("channels.memberChannelsTitle", { name }),
        });
    }

    async openMemberChannels(email: string, name: string, timeout = 15_000): Promise<Locator> {
        const menu = await this.openActions(email, name, timeout);
        await this.clickMenuItem(menu, t("directoryCompany.channelsAction"), timeout);
        const dialog = this.memberChannelsDialog(name);
        await expect(dialog).toBeVisible({ timeout });
        return dialog;
    }
}
