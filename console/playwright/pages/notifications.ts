import { expect, type Locator, type Page } from "@playwright/test";
import type { TranslationKey } from "../../src/i18n/catalog";
import { t } from "../fixtures/i18n";
import type { PushStubState, PushStubVisibilityInput } from "../stubs/push";
import { ShellPage } from "./shell";

function escapeRegExp(value: string): string {
    return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

export async function readPushStub(page: Page): Promise<PushStubState> {
    return page.evaluate(() => {
        const raw = (window as unknown as { __pophPushStub?: PushStubState }).__pophPushStub;
        if (raw === undefined) {
            throw new Error("the push stub is not installed");
        }
        return {
            permissionRequests: raw.permissionRequests,
            subscribeCalls: raw.subscribeCalls,
            unsubscribeCalls: raw.unsubscribeCalls,
            notifications: raw.notifications,
            shownNotifications: raw.shownNotifications,
            chimes: raw.chimes,
            templateMessages: raw.templateMessages,
            permission: raw.permission,
            subscriptionActive: raw.subscriptionActive,
        };
    });
}

export async function setStubVisibility(page: Page, value: PushStubVisibilityInput): Promise<void> {
    await page.evaluate((next) => {
        const raw = (
            window as unknown as {
                __pophPushStub?: { setVisibility(value: PushStubVisibilityInput): void };
            }
        ).__pophPushStub;
        if (raw === undefined) {
            throw new Error("the push stub is not installed");
        }
        raw.setVisibility(next);
    }, value);
}

export class NotificationsPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async gotoInbox(orgId: string): Promise<void> {
        await this.page.goto(`${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/inbox`);
    }

    async waitForShell(timeout = 30_000): Promise<void> {
        const shell = new ShellPage(this.page, this.baseUrl);
        await expect(shell.accountButton()).toBeVisible({ timeout });
    }

    prompt(): Locator {
        return this.page.locator(".poph-notify-prompt");
    }

    promptCard(): Locator {
        return this.page.locator('.poph-notify-prompt[data-variant="card"]');
    }

    promptStrip(): Locator {
        return this.page.locator('.poph-notify-prompt[data-variant="strip"]');
    }

    enableButton(): Locator {
        return this.prompt().getByRole("button", {
            name: t("notifications.promptEnable"),
            exact: true,
        });
    }

    dismissButton(): Locator {
        return this.prompt().getByRole("button", {
            name: t("notifications.promptDismiss"),
            exact: true,
        });
    }

    async openSettings(): Promise<void> {
        const shell = new ShellPage(this.page, this.baseUrl);
        await shell.openAccountMenu();
        const prefix = t("shell.accountNotifications", { state: "" }).trim();
        await shell
            .accountMenu()
            .getByRole("menuitem", { name: new RegExp(`^${escapeRegExp(prefix)}`) })
            .click();
    }

    dialog(): Locator {
        return this.page.getByRole("dialog", { name: t("notifications.dialogTitle") });
    }

    statusLabel(): Locator {
        return this.dialog().locator(".poph-notify-settings__status-label");
    }

    statusSentence(): Locator {
        return this.dialog().locator(".poph-notify-settings__status-sentence");
    }

    deviceSwitch(): Locator {
        return this.dialog().getByRole("switch", {
            name: new RegExp(escapeRegExp(t("notifications.deviceSwitch"))),
        });
    }

    soundSwitch(): Locator {
        return this.dialog().getByRole("switch", {
            name: new RegExp(escapeRegExp(t("notifications.soundSwitch"))),
        });
    }

    testButton(): Locator {
        return this.dialog().getByRole("button", {
            name: t("notifications.sendTest"),
            exact: true,
        });
    }

    feedback(): Locator {
        return this.dialog().locator(".poph-notify-settings__feedback");
    }

    guidance(key: TranslationKey): Locator {
        return this.dialog().locator(".poph-notify-guidance").getByText(t(key));
    }

    async closeSettings(): Promise<void> {
        const dialog = this.dialog();
        const close = dialog.getByRole("button", {
            name: t("notifications.close"),
            exact: true,
        });
        await close.first().click();
        await expect(dialog).toBeHidden({ timeout: 15_000 });
    }
}
