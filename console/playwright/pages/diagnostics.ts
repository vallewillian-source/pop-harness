import { expect, type Locator, type Page } from "@playwright/test";
import { t } from "../fixtures/i18n";

export class DiagnosticsPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async gotoRoute(orgId: string, route: "diagnostico" | "operacao"): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/${route}`);
    }

    heading(): Locator {
        return this.page.getByRole("heading", { name: t("diagnostics.pageTitle") });
    }

    summaryHeading(): Locator {
        return this.page.getByRole("heading", { name: t("diagnostics.sectionSummary") });
    }

    serverCheck(): Locator {
        return this.page.getByText(t("diagnostics.checkServer"), { exact: true }).first();
    }

    serviceCheck(): Locator {
        return this.page.getByText(t("diagnostics.checkService"), { exact: true }).first();
    }

    pluginsHint(): Locator {
        return this.page.getByText(t("diagnostics.sectionPluginsHint"), { exact: true });
    }

    commandsHeading(): Locator {
        return this.page.getByRole("heading", { name: t("diagnostics.sectionCommands") });
    }

    async expectLoaded(): Promise<void> {
        await expect(this.heading()).toBeVisible({ timeout: 30_000 });
        await expect(this.summaryHeading()).toBeVisible({ timeout: 30_000 });
        await expect(this.serverCheck()).toBeVisible({ timeout: 30_000 });
    }
}
