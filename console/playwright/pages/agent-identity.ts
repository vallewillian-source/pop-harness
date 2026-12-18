import { expect, type Locator, type Page } from "@playwright/test";
import { t, type Tx } from "../fixtures/i18n";
import { AgentPage } from "./agent";

export const AVATAR_COLORS = [
    { key: "blue", labelKey: "agentAvatar.colorBlue" },
    { key: "cyan", labelKey: "agentAvatar.colorCyan" },
    { key: "teal", labelKey: "agentAvatar.colorTeal" },
    { key: "emerald", labelKey: "agentAvatar.colorEmerald" },
    { key: "amber", labelKey: "agentAvatar.colorAmber" },
    { key: "orange", labelKey: "agentAvatar.colorOrange" },
    { key: "rose", labelKey: "agentAvatar.colorRose" },
    { key: "indigo", labelKey: "agentAvatar.colorIndigo" },
] as const satisfies readonly { key: string; labelKey: Tx }[];

export type AvatarColorKey = (typeof AVATAR_COLORS)[number]["key"];

export function avatarColorLabel(key: AvatarColorKey): string {
    const found = AVATAR_COLORS.find((item) => item.key === key);
    return found === undefined ? key : t(found.labelKey);
}

export class AgentIdentityPage extends AgentPage {
    constructor(page: Page, baseUrl: string) {
        super(page, baseUrl);
    }

    editAvatarButton(agentName: string): Locator {
        return this.page.getByRole("button", {
            name: t("agentAvatar.editTrigger", { name: agentName }),
        });
    }

    avatarDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("agentAvatar.modalTitle") });
    }

    async openAvatarEditor(agentName: string): Promise<void> {
        await this.editAvatarButton(agentName).click();
        await expect(this.avatarDialog()).toBeVisible({ timeout: 30_000 });
    }

    imageInput(): Locator {
        return this.avatarDialog().locator('input[type="file"]');
    }

    async chooseImage(file: {
        name: string;
        mimeType: string;
        buffer: Buffer;
    }): Promise<void> {
        await this.imageInput().setInputFiles(file);
    }

    dropzone(): Locator {
        return this.avatarDialog().getByRole("button", {
            name: t("agentAvatar.dropzoneTitle"),
        });
    }

    saveAvatarButton(): Locator {
        return this.avatarDialog().getByRole("button", {
            name: t("agentAvatar.save"),
            exact: true,
        });
    }

    cancelAvatarButton(): Locator {
        return this.avatarDialog().getByRole("button", { name: t("common.cancel") });
    }

    removeImageButton(): Locator {
        return this.avatarDialog().getByRole("button", {
            name: t("agentAvatar.removeImage"),
            exact: true,
        });
    }

    changeImageButton(): Locator {
        return this.avatarDialog().getByRole("button", {
            name: t("agentAvatar.changeImage"),
        });
    }

    colorRadio(key: AvatarColorKey): Locator {
        return this.avatarDialog().getByRole("radio", { name: avatarColorLabel(key) });
    }

    colorPicker(): Locator {
        return this.avatarDialog().getByRole("radiogroup", {
            name: t("agentAvatar.colorPickerLabel"),
        });
    }

    imageTypeError(): Locator {
        return this.avatarDialog().getByRole("alert").filter({
            hasText: t("agentAvatar.imageTypeError"),
        });
    }

    imageSizeError(): Locator {
        return this.avatarDialog().getByRole("alert").filter({
            hasText: t("agentAvatar.imageSizeError"),
        });
    }

    async expectDialogHidden(): Promise<void> {
        await expect(this.avatarDialog()).toBeHidden({ timeout: 30_000 });
    }

    async headerAvatarHasPhoto(agentName: string): Promise<boolean> {
        return this.editAvatarButton(agentName).evaluate((element) => {
            const image = element.querySelector("img.sofa-avatar__image");
            return image !== null && (image as HTMLImageElement).naturalWidth > 0;
        });
    }

    async expectHeaderPhoto(agentName: string): Promise<void> {
        await expect
            .poll(() => this.headerAvatarHasPhoto(agentName), { timeout: 30_000 })
            .toBe(true);
    }

    async expectHeaderInitials(agentName: string): Promise<void> {
        await expect
            .poll(
                async () => {
                    const photo = await this.headerAvatarHasPhoto(agentName).catch(
                        () => false,
                    );
                    const initials = await this.editAvatarButton(agentName)
                        .locator(".sofa-avatar__initials")
                        .count();
                    return photo === false && initials > 0;
                },
                { timeout: 30_000 },
            )
            .toBe(true);
    }

    async dialogPreviewHasPhoto(): Promise<boolean> {
        return this.avatarDialog().evaluate((element) => {
            const images = element.querySelectorAll("img");
            return [...images].some(
                (image) =>
                    image.src.startsWith("blob:") &&
                    (image as HTMLImageElement).naturalWidth > 0,
            );
        });
    }

    async expectPreviewPhoto(): Promise<void> {
        await expect
            .poll(() => this.dialogPreviewHasPhoto(), { timeout: 30_000 })
            .toBe(true);
    }

    async swatchRingToken(key: AvatarColorKey): Promise<string> {
        const token = await this.colorRadio(key).evaluate((element) => {
            return getComputedStyle(element).getPropertyValue("--poph-swatch").trim();
        });
        return token;
    }

    identityNameInput(): Locator {
        return this.page.getByLabel(t("agentSpeech.nameLabel"));
    }

    identityRoleInput(): Locator {
        return this.page.getByLabel(t("agentSpeech.roleLabel"));
    }

    styleSelect(): Locator {
        return this.page.getByLabel(t("agentSpeech.styleLabel"));
    }

    saveChangesButton(): Locator {
        return this.page.getByRole("button", { name: t("agentHeader.saveSubmit") });
    }

    async gotoHome(orgId: string): Promise<void> {
        await this.page.goto(
            `${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/inicio`,
        );
    }

    async gotoAgentsList(orgId: string): Promise<void> {
        await this.page.goto(
            `${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/agents`,
        );
    }

    async gotoConversation(orgId: string, conversationId: string): Promise<void> {
        await this.page.goto(
            `${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/inbox/${encodeURIComponent(conversationId)}`,
        );
    }

    homeAgentLink(agentName: string): Locator {
        return this.page.getByRole("link", { name: agentName, exact: true });
    }

    async homeCardHasPhoto(agentName: string): Promise<boolean> {
        const link = this.homeAgentLink(agentName);
        if ((await link.count()) === 0) return false;
        return link.first().evaluate((element) => {
            const card = element.closest(".poph-hm-agent");
            if (card === null) return false;
            const image = card.querySelector("img.sofa-avatar__image");
            return image !== null && (image as HTMLImageElement).naturalWidth > 0;
        });
    }

    async agentsRowHasPhoto(agentName: string): Promise<boolean> {
        const cell = this.page.getByText(agentName, { exact: true });
        if ((await cell.count()) === 0) return false;
        return cell
            .first()
            .evaluate((element) => {
                const row = element.closest("tr");
                const scope: Element = row ?? element;
                const image = scope.querySelector("img.sofa-avatar__image");
                return image !== null && (image as HTMLImageElement).naturalWidth > 0;
            });
    }

    rightPanel(): Locator {
        return this.page.getByRole("complementary", {
            name: t("inbox.workspacePanelRegion"),
        });
    }

    async rightPanelHasPhoto(): Promise<boolean> {
        if ((await this.rightPanel().count()) === 0) return false;
        return this.rightPanel().evaluate((element) => {
            const images = element.querySelectorAll("img.sofa-avatar__image");
            return [...images].some(
                (image) => (image as HTMLImageElement).naturalWidth > 0,
            );
        });
    }

    async pollPhotoWithReload(check: () => Promise<boolean>): Promise<void> {
        let attempts = 0;
        await expect
            .poll(
                async () => {
                    attempts += 1;
                    if (attempts === 6) {
                        await this.page.reload().catch(() => undefined);
                    }
                    return check().catch(() => false);
                },
                { timeout: 60_000 },
            )
            .toBe(true);
    }

    async expectRightPanelPhoto(): Promise<void> {
        await this.pollPhotoWithReload(() => this.rightPanelHasPhoto());
    }

    async expectHomePhoto(agentName: string): Promise<void> {
        await this.pollPhotoWithReload(() => this.homeCardHasPhoto(agentName));
    }

    async expectListPhoto(agentName: string): Promise<void> {
        await this.pollPhotoWithReload(() =>
            this.agentsRowHasPhoto(agentName),
        );
    }

    async conversationRingStyle(): Promise<string> {
        if ((await this.rightPanel().count()) === 0) return "";
        return this.rightPanel().evaluate((element) => {
            const avatar = element.querySelector(".sofa-avatar");
            return avatar?.getAttribute("style") ?? "";
        });
    }

    async expectConversationRing(key: AvatarColorKey): Promise<void> {
        await expect
            .poll(
                async () =>
                    (await this.conversationRingStyle()).includes(
                        `var(--poph-agent-ring-${key})`,
                    ),
                { timeout: 30_000 },
            )
            .toBe(true);
    }

    async homeRingStyle(agentName: string): Promise<string> {
        const link = this.homeAgentLink(agentName);
        if ((await link.count()) === 0) return "";
        return link.first().evaluate((element) => {
            const card = element.closest(".poph-hm-agent");
            return card?.querySelector(".sofa-avatar")?.getAttribute("style") ?? "";
        });
    }

    async expectHomeRing(agentName: string, key: AvatarColorKey): Promise<void> {
        await expect
            .poll(
                async () =>
                    (await this.homeRingStyle(agentName)).includes(
                        `var(--poph-agent-ring-${key})`,
                    ),
                { timeout: 30_000 },
            )
            .toBe(true);
    }

    async listRingStyle(agentName: string): Promise<string> {
        const cell = this.page.getByText(agentName, { exact: true });
        if ((await cell.count()) === 0) return "";
        return cell.first().evaluate((element) => {
            const row = element.closest("tr");
            return row?.querySelector(".sofa-avatar")?.getAttribute("style") ?? "";
        });
    }

    async expectListRing(agentName: string, key: AvatarColorKey): Promise<void> {
        await expect
            .poll(
                async () =>
                    (await this.listRingStyle(agentName)).includes(
                        `var(--poph-agent-ring-${key})`,
                    ),
                { timeout: 30_000 },
            )
            .toBe(true);
    }

    stagedRemovalNote(): Locator {
        return this.avatarDialog().getByText(t("agentAvatar.stagedRemovalNote"));
    }

    currentImageMeta(): Locator {
        return this.avatarDialog().getByText(t("agentAvatar.currentImage"));
    }
}
