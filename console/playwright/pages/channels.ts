import { expect, type Locator, type Page } from "@playwright/test";
import { t } from "../fixtures/i18n";

function escapeRegExp(value: string): string {
    return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export class ChannelsPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async goto(orgId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/channels`);
    }

    async gotoElement(orgId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/channels/element`);
    }

    whatsappHeading(): Locator {
        return this.page.getByRole("heading", { name: t("channels.emptyWhatsappTitle"), exact: true });
    }

    siteHeading(): Locator {
        return this.page.getByRole("heading", { name: t("channels.siteName"), exact: true });
    }

    matrixHeading(): Locator {
        return this.page.getByRole("heading", { name: t("channels.elementName"), exact: true });
    }

    whatsappCard(): Locator {
        return this.page.locator(".poph-ch-card").filter({ hasText: t("channels.emptyWhatsappTitle") }).first();
    }

    siteCard(): Locator {
        return this.page.locator(".poph-ch-card").filter({ hasText: t("channels.siteName") }).first();
    }

    matrixCard(): Locator {
        return this.page.locator(".poph-ch-card").filter({ hasText: t("channels.elementName") }).first();
    }

    notice(text: string): Locator {
        return this.page.getByText(text, { exact: true });
    }

    emptyTitle(): Locator {
        return this.page.getByText(t("channels.emptyConnectTitle"));
    }

    siteCardCopyButton(): Locator {
        return this.siteCard().getByRole("button", { name: t("channels.copyCode") });
    }

    siteCardOpenButton(): Locator {
        return this.siteCard().getByRole("button", { name: t("channels.openChatbot") });
    }

    connectChannelButton(): Locator {
        return this.page.getByRole("button", { name: t("channels.connectChannel") });
    }

    connectMenuItem(label: string): Locator {
        return this.page.getByRole("menuitem", { name: label });
    }

    siteDrawerCopyButton(): Locator {
        return this.siteDrawer().getByRole("button", { name: t("channels.copyCode") }).first();
    }

    siteDrawerCopiedButton(): Locator {
        return this.siteDrawer().getByRole("button", { name: t("channels.copied") }).first();
    }

    async openSiteDrawerFromHeader(timeout = 30_000): Promise<void> {
        await expect(this.connectChannelButton()).toBeVisible({ timeout });
        await this.connectChannelButton().click();
        await this.connectMenuItem(t("channels.connectSite")).click();
        await expect(this.siteDrawer()).toBeVisible({ timeout });
    }

    matrixConnectButton(): Locator {
        return this.matrixCard().getByRole("button", { name: t("channels.connectElement") });
    }

    whatsappManageButton(): Locator {
        return this.whatsappCard().getByRole("button", { name: t("channels.manage"), exact: true });
    }

    whatsappReconnectButton(): Locator {
        return this.whatsappCard().getByRole("button", { name: t("channels.reconnect"), exact: true });
    }

    async expectWhatsappDisconnected(timeout = 30_000): Promise<void> {
        await expect(this.whatsappCard()).toBeVisible({ timeout });
        await expect(this.whatsappCard().getByText(t("channels.statusDisconnected"))).toBeVisible({ timeout });
        await expect(this.whatsappReconnectButton()).toBeVisible({ timeout });
    }

    async expectWhatsappConnected(timeout = 30_000): Promise<void> {
        await expect(this.whatsappCard()).toBeVisible({ timeout });
        await expect(this.whatsappCard().getByText(t("channels.statusConnected"))).toBeVisible({ timeout });
        await expect(this.whatsappManageButton()).toBeVisible({ timeout });
    }

    siteDrawer(): Locator {
        return this.page.getByRole("dialog").filter({ hasText: t("channels.siteActive") }).first();
    }

    siteSwitch(): Locator {
        return this.siteDrawer().getByRole("switch").first();
    }

    async switchChecked(locator: Locator): Promise<boolean> {
        return locator.evaluate((element) => {
            const input = element as HTMLInputElement;
            if (typeof input.checked === "boolean") return input.checked;
            return element.getAttribute("aria-checked") === "true";
        });
    }

    siteSnippet(): Locator {
        return this.siteDrawer().locator("pre");
    }

    siteSaveButton(): Locator {
        return this.siteDrawer().getByRole("button", { name: t("channels.save"), exact: true });
    }

    siteCloseButton(): Locator {
        return this.siteDrawer().getByRole("button", { name: t("whatsapp.close"), exact: true }).first();
    }

    async openSiteDrawer(timeout = 30_000): Promise<void> {
        await this.siteCardOpenButton().click();
        await expect(this.siteDrawer()).toBeVisible({ timeout });
    }

    async closeSiteDrawer(): Promise<void> {
        await this.siteCloseButton().click();
        await expect(this.siteDrawer()).toBeHidden({ timeout: 15_000 });
    }

    addOtherNumberButton(): Locator {
        return this.page.getByRole("button", { name: t("channels.addOtherNumber") }).first();
    }

    startWhatsappButton(): Locator {
        return this.page.getByRole("button", { name: t("channels.connect"), exact: true }).first();
    }

    async startWhatsappConnection(timeout = 30_000): Promise<void> {
        await expect(
            this.page.getByRole("heading", { name: t("shell.navChannels"), exact: true }),
        ).toBeVisible({ timeout });
        const other = this.addOtherNumberButton();
        if (await other.isVisible().catch(() => false)) {
            await other.click();
            return;
        }
        const start = this.startWhatsappButton();
        if (await start.isVisible().catch(() => false)) {
            await start.click();
            return;
        }
        await expect(this.connectChannelButton()).toBeVisible({ timeout });
        await this.connectChannelButton().click();
        await this.connectMenuItem(t("channels.connectWhatsapp")).click();
    }

    async isMobileLayout(): Promise<boolean> {
        return this.page.evaluate(() => window.matchMedia("(max-width: 780px)").matches);
    }

    memberOwnerName(name: string): Locator {
        return this.page
            .locator(".poph-ch-member__name:visible, .poph-ch-card__mobile-line:visible")
            .filter({ hasText: name })
            .first();
    }

    agentOwnerChip(name: string): Locator {
        return this.page
            .locator(".poph-ch-agent:visible, .poph-ch-card__mobile-line:visible")
            .filter({ hasText: name })
            .first();
    }

    noOwnerChip(): Locator {
        return this.page
            .locator(".poph-ch-owner-warning:visible, .poph-ch-card__mobile-line:visible")
            .filter({ hasText: t("channels.noOwner") })
            .first();
    }

    chooseOwnerButton(): Locator {
        return this.page.getByRole("button", { name: t("channels.chooseOwner"), exact: true }).first();
    }

    answeredBySelect(): Locator {
        return this.whatsappDrawer().getByRole("combobox", {
            name: t("channels.answeredBy"),
        });
    }

    drawerSaveButton(): Locator {
        return this.whatsappDrawer().getByRole("button", { name: t("whatsapp.save"), exact: true });
    }

    drawerSavedNotice(): Locator {
        return this.whatsappDrawer().getByText(t("whatsapp.saved"), { exact: true });
    }

    changeOwnerDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("channels.changeOwnerTitle") });
    }

    changeOwnerConfirmButton(): Locator {
        return this.changeOwnerDialog().getByRole("button", {
            name: t("channels.changeOwnerConfirm"),
            exact: true,
        });
    }

    whatsappDrawer(): Locator {
        return this.page.getByRole("dialog").filter({ hasText: t("whatsapp.deviceConnected") }).first();
    }

    whatsappDrawerDisconnectButton(): Locator {
        return this.whatsappDrawer().getByRole("button", { name: t("whatsapp.disconnect"), exact: true });
    }

    async openWhatsappDrawer(timeout = 30_000): Promise<void> {
        await this.whatsappManageButton().click();
        await expect(this.whatsappDrawer()).toBeVisible({ timeout });
        await expect(this.whatsappDrawerDisconnectButton()).toBeEnabled({ timeout });
    }

    disconnectDialog(): Locator {
        return this.page.getByRole("dialog").filter({ hasText: t("whatsapp.disconnectDescription") }).first();
    }

    disconnectConfirmButton(): Locator {
        return this.disconnectDialog().getByRole("button", { name: t("whatsapp.disconnectConfirm"), exact: true });
    }

    disconnectError(): Locator {
        return this.disconnectDialog().getByText(t("whatsapp.disconnectError"));
    }

    async disconnectWhatsapp(): Promise<void> {
        await this.whatsappDrawerDisconnectButton().click();
        await expect(this.disconnectDialog()).toBeVisible({ timeout: 15_000 });
        await this.disconnectConfirmButton().click();
    }

    elementDrawer(): Locator {
        return this.page.getByRole("dialog").filter({ hasText: t("element.drawerTitle") }).first();
    }

    elementSwitch(): Locator {
        return this.elementDrawer().getByRole("switch").first();
    }

    elementCancelButton(): Locator {
        return this.elementDrawer().getByRole("button", { name: t("element.drawerCancel"), exact: true });
    }

    async openElementDrawer(timeout = 30_000): Promise<void> {
        await this.matrixConnectButton().click();
        await expect(this.elementDrawer()).toBeVisible({ timeout });
    }

    async closeElementDrawer(): Promise<void> {
        await this.elementCancelButton().click();
        await expect(this.elementDrawer()).toBeHidden({ timeout: 15_000 });
    }

    moduleOff(): Locator {
        return this.page.getByText(t("element.moduleOff"));
    }

    elementNotConfigured(): Locator {
        return this.page.getByText(t("element.notConfigured"));
    }

    enableModuleButton(): Locator {
        return this.page.getByRole("button", { name: t("element.enableModule") });
    }

    advancedRow(agentName: string): Locator {
        return this.page.getByRole("row").filter({ hasText: agentName }).first();
    }

    schemaButtonFor(agentName: string): Locator {
        return this.advancedRow(agentName).getByRole("button", { name: t("channels.schema"), exact: true }).first();
    }

    schemaDrawer(): Locator {
        return this.page.getByRole("dialog").filter({ hasText: t("whatsapp.schemaTitle") }).first();
    }

    schemaConfigInput(): Locator {
        return this.schemaDrawer().getByLabel(t("whatsapp.configJson"));
    }

    schemaSaveButton(): Locator {
        return this.schemaDrawer().getByRole("button", { name: t("whatsapp.saveSchema"), exact: true });
    }

    async openSchemaFor(agentName: string, timeout = 30_000): Promise<void> {
        await expect(this.schemaButtonFor(agentName)).toBeVisible({ timeout });
        await this.schemaButtonFor(agentName).click();
        await expect(this.schemaDrawer()).toBeVisible({ timeout });
    }

    async expectManifestVisible(manifestText: string, timeout = 30_000): Promise<void> {
        await expect(this.page.getByText(new RegExp(escapeRegExp(manifestText))).first()).toBeVisible({ timeout });
    }
}
