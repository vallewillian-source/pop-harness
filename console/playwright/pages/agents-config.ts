import type { Locator, Page } from "@playwright/test";
import { t } from "../fixtures/i18n";
import { AgentPage } from "./agent";

export class AgentsConfigPage extends AgentPage {
    constructor(page: Page, baseUrl: string) {
        super(page, baseUrl);
    }

    linkGroupButton(): Locator {
        return this.page.getByRole("button", { name: t("agentKnowledgeTab.linkGroup") }).first();
    }

    addKnowledgeButton(): Locator {
        return this.page.getByRole("button", { name: t("agentKnowledgeTab.addKnowledge") });
    }

    async openAddMenuItem(key: "agentKnowledgeTab.addUpload" | "agentKnowledgeTab.addSite"): Promise<void> {
        await this.addKnowledgeButton().click();
        await this.page.getByRole("menuitem", { name: t(key) }).click();
    }

    linkDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("agentKnowledgeTab.linkTitle") });
    }

    linkGroupCheckbox(groupName: string): Locator {
        return this.linkDialog().getByRole("checkbox", { name: groupName });
    }

    linkConfirmButton(): Locator {
        return this.linkDialog().getByRole("button", { name: t("agentKnowledgeTab.linkConfirm") });
    }

    groupsRegion(): Locator {
        return this.page.getByRole("group", { name: t("agentKnowledgeTab.groupsListLabel") });
    }

    groupButton(groupName: string): Locator {
        return this.groupsRegion().getByRole("button").filter({ hasText: groupName });
    }

    summaryLine(): Locator {
        return this.page.locator(".poph-knw__totals");
    }

    newSnippetButton(): Locator {
        return this.page.getByRole("button", { name: t("agentKnowledgeTab.newSnippet") });
    }

    createFirstSnippetButton(): Locator {
        return this.page.getByRole("button", { name: t("agentKnowledgeTab.snippetsCreateFirst") });
    }

    snippetDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("agentKnowledgeTab.snippetNewTitle") });
    }

    unlinkButton(): Locator {
        return this.page.getByRole("button", { name: t("agentKnowledgeTab.unlink"), exact: true });
    }

    unlinkDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("agentKnowledgeTab.unlinkTitle") });
    }

    uploadDrawer(): Locator {
        return this.page.getByRole("dialog", { name: t("agentKnowledgeTab.uploadTitle") });
    }

    uploadFileInput(): Locator {
        return this.uploadDrawer().locator('input[type="file"]');
    }

    uploadDoneButton(): Locator {
        return this.uploadDrawer().getByRole("button", { name: t("agentKnowledgeTab.uploadDone") });
    }

    siteDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("agentKnowledgeTab.siteTitle") });
    }

    siteUrlInput(): Locator {
        return this.siteDialog().getByLabel(t("agentKnowledgeTab.siteUrl"));
    }

    siteImportButton(): Locator {
        return this.siteDialog().getByRole("button", { name: t("agentKnowledgeTab.siteImport") });
    }

    uploadFileButton(): Locator {
        return this.page.getByRole("button", { name: t("agentFilesTab.upload") }).first();
    }

    uploadFileDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("agentFilesTab.uploadDialogTitle") });
    }

    libraryFileInput(): Locator {
        return this.uploadFileDialog().locator('input[type="file"]');
    }

    librarySendButton(): Locator {
        return this.uploadFileDialog().getByRole("button", { name: t("agentFilesTab.uploadConfirm") });
    }

    filesTable(): Locator {
        return this.page.getByRole("table", { name: t("agentFilesTab.tableLabel") });
    }

    fileRow(name: string): Locator {
        return this.filesTable().locator("tr").filter({ hasText: name });
    }

    fileDownloadButton(name: string): Locator {
        return this.page.getByRole("button", {
            name: t("agentFilesTab.downloadFile", { name }),
        });
    }

    fileDeleteButton(name: string): Locator {
        return this.page.getByRole("button", {
            name: t("agentFilesTab.deleteLabel", { name }),
        });
    }

    deleteFileDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("agentFilesTab.deleteTitle") });
    }

    handoffSwitch(): Locator {
        return this.page.getByLabel(t("agentServiceTab.handoffSwitch"));
    }

    defaultDepartmentSelect(): Locator {
        return this.page.getByLabel(t("agentServiceTab.defaultDepartmentLabel"));
    }

    handoffDepartmentSelect(): Locator {
        return this.page.getByLabel(t("agentServiceTab.handoffDepartmentLabel"));
    }

    createDepartmentButton(): Locator {
        return this.page.getByRole("button", { name: t("agentServiceTab.createDepartment") }).first();
    }

    departmentDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("agentServiceTab.newDepartmentTitle") });
    }

    reasonInput(): Locator {
        return this.page.getByPlaceholder(t("agentServiceTab.reasonPlaceholder"));
    }

    addReasonButton(): Locator {
        return this.page.getByRole("button", { name: t("agentServiceTab.addReason") });
    }

    saveChangesButton(): Locator {
        return this.page.getByRole("button", { name: t("agentHeader.saveSubmit") });
    }

    restoreDefaultsButton(): Locator {
        return this.page.getByRole("button", { name: t("agentAdvancedTab.restoreDefaults") });
    }

    presetButton(name: string): Locator {
        return this.page.getByRole("button", { name }).first();
    }

    modelSelect(): Locator {
        return this.page.getByRole("combobox", { name: t("agentAdvancedTab.fieldModel") });
    }

    fieldInput(labelKey: Parameters<typeof t>[0]): Locator {
        return this.page.getByLabel(t(labelKey));
    }

    gateButton(gateTitle: string): Locator {
        return this.page.getByRole("button", {
            name: t("agentAdvancedTab.gateMenuLabel", { gate: gateTitle }),
        });
    }
}
