import type { Locator, Page } from "@playwright/test";
import { t, type Tx } from "../fixtures/i18n";

function escapeRegExp(value: string): string {
    return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function attributeSelector(name: string, value: string): string {
    return `[${name}="${value.replace(/\\/g, "\\\\").replace(/"/g, '\\"')}"]`;
}

export type ConversationOwner = "human" | "ai" | "queue" | "closed";
export type InboxSection = "queue" | "mine" | "active";
export type OwnerBadgeKind = "ai" | "human" | "mine" | "closed";

export class ReactivityPage {
    readonly page: Page;

    constructor(page: Page) {
        this.page = page;
    }

    listRegion(): Locator {
        return this.page.getByRole("complementary", { name: t("inbox.workspaceListRegion") });
    }

    conversationRegion(): Locator {
        return this.page.getByRole("region", { name: t("inbox.workspaceConversationRegion") });
    }

    panelRegion(): Locator {
        return this.page.getByRole("complementary", {
            name: t("inbox.workspacePanelRegion"),
            exact: true,
        });
    }

    panel(): Locator {
        return this.page.getByRole("complementary", {
            name: t("conversation.rightTabDetails"),
            exact: true,
        });
    }

    row(name: string): Locator {
        return this.listRegion()
            .locator("li.poph-conv-item")
            .filter({
                has: this.page.getByRole("link", {
                    name: t("inbox.openConversation", { name }),
                }),
            });
    }

    rowByConversationId(conversationId: string): Locator {
        return this.listRegion().locator(
            `li.poph-conv-item${attributeSelector("data-conversation-id", conversationId)}`,
        );
    }

    rows(): Locator {
        return this.listRegion().locator("li.poph-conv-item");
    }

    rowLink(name: string): Locator {
        return this.row(name).locator(".poph-conv-item__row");
    }

    rowDetails(name: string): Locator {
        return this.rowLink(name);
    }

    rowName(name: string): Locator {
        return this.row(name).locator(".poph-conv-item__name");
    }

    rowPreview(name: string): Locator {
        return this.row(name).locator(".poph-conv-item__preview");
    }

    rowAuthor(name: string): Locator {
        return this.row(name).locator(".poph-conv-item__author");
    }

    rowTime(name: string): Locator {
        return this.row(name).locator(".poph-conv-item__time");
    }

    rowWait(name: string): Locator {
        return this.row(name).locator(".poph-conv-item__wait");
    }

    rowWaiting(name: string): Locator {
        return this.rowWait(name);
    }

    rowUnread(name: string): Locator {
        return this.row(name).locator(".poph-conv-item__unread");
    }

    rowViaNumber(name: string): Locator {
        return this.row(name).locator(".poph-conv-item__via:not(.poph-conv-item__member)");
    }

    rowMemberLine(name: string): Locator {
        return this.row(name).locator(".poph-conv-item__member");
    }

    rowTyping(name: string): Locator {
        return this.row(name).locator(".poph-conv-item__typing");
    }

    rowBadge(name: string, kind?: OwnerBadgeKind): Locator {
        const selector = kind === undefined
            ? ".poph-conv-item__badge"
            : `.poph-conv-item__badge--${kind}`;
        return this.row(name).locator(selector);
    }

    rowOwnerBadge(name: string, kind: OwnerBadgeKind): Locator {
        return this.rowBadge(name, kind);
    }

    rowAvatar(name: string): Locator {
        return this.row(name).locator(".poph-conv-item__avatar");
    }

    rowAvatarImage(name: string): Locator {
        return this.row(name).locator(".poph-conv-item__avatar img");
    }

    rowAssumeButton(name: string): Locator {
        return this.row(name).getByRole("button", { name: t("inbox.assume") });
    }

    section(section: InboxSection): Locator {
        return this.listRegion().locator(`.poph-inbox-group--${section}`);
    }

    sectionByTitle(key: Tx): Locator {
        return this.listRegion().getByRole("region", { name: t(key) });
    }

    sectionCount(section: InboxSection): Locator {
        return this.section(section).locator(".poph-inbox-group__count");
    }

    sectionRows(section: InboxSection): Locator {
        return this.section(section).locator("li.poph-conv-item");
    }

    scopeTab(shortLabel: string): Locator {
        return this.listRegion().getByRole("tab", { name: shortLabel });
    }

    scopeTabCount(shortLabel: string): Locator {
        return this.scopeTab(shortLabel).locator(".poph-inbox-tab__count");
    }

    tabAll(): Locator {
        return this.scopeTab(t("inbox.presetAllShort"));
    }

    tabQueue(): Locator {
        return this.scopeTab(t("inbox.presetQueueShort"));
    }

    tabMine(): Locator {
        return this.scopeTab(t("inbox.presetMineShort"));
    }

    tabAi(): Locator {
        return this.scopeTab(t("inbox.presetAiShort"));
    }

    tabClosed(): Locator {
        return this.scopeTab(t("inbox.presetClosedShort"));
    }

    activeScopeTab(): Locator {
        return this.listRegion().locator(".poph-inbox-tab--active");
    }

    liveIndicator(): Locator {
        return this.listRegion().locator(".poph-inbox-live");
    }

    loadingSkeleton(): Locator {
        return this.page.getByLabel(t("inbox.loadingLabel"), { exact: true });
    }

    list(): Locator {
        return this.listRegion().locator("ul.poph-inbox-list");
    }

    listSearchInput(): Locator {
        return this.listRegion().getByLabel(t("inbox.searchLabel"));
    }

    listFiltersButton(): Locator {
        return this.listRegion().getByRole("button", { name: t("inbox.filters") });
    }

    loadMoreButton(): Locator {
        return this.listRegion().getByRole("button", { name: t("inbox.loadMore") });
    }

    closedTodayLink(): Locator {
        return this.listRegion().locator(".poph-inbox-closedlink");
    }

    emptyFilteredRegion(): Locator {
        return this.listRegion().getByRole("region", { name: t("inbox.emptyFilteredTitle") });
    }

    railItem(label: string): Locator {
        return this.page
            .locator(".poph-navrail__item")
            .filter({ has: this.page.getByText(label, { exact: true }) });
    }

    shellInboxLink(): Locator {
        return this.page.getByRole("link", { name: t("shell.navInbox") });
    }

    shellInboxCount(): Locator {
        return this.shellInboxLink().locator(".poph-navrail__count");
    }

    shellDepartmentItem(name: string): Locator {
        return this.railItem(name);
    }

    shellDepartmentCount(name: string): Locator {
        return this.shellDepartmentItem(name).locator(".poph-navrail__count");
    }

    orgSwitcherButton(orgName: string): Locator {
        return this.page.getByRole("button", {
            name: t("navigation.organizationSwitcher", { name: orgName }),
        });
    }

    orgSwitcherMenu(): Locator {
        return this.page.getByRole("menu", { name: t("navigation.organizationMenu") });
    }

    orgMenuItem(label: string): Locator {
        return this.orgSwitcherMenu().getByRole("menuitem", { name: label });
    }

    async documentTitle(): Promise<string> {
        return this.page.title();
    }

    header(): Locator {
        return this.conversationRegion().locator(".poph-conv-head");
    }

    headerTitle(): Locator {
        return this.header().locator(".poph-conv-head__title");
    }

    headerSubtitle(): Locator {
        return this.header().locator(".poph-conv-head__subtitle");
    }

    headerTags(): Locator {
        return this.header().locator(".poph-conv-head__tag");
    }

    headerTag(text: string | RegExp): Locator {
        return this.headerTags().filter({ hasText: text });
    }

    headerAvatar(): Locator {
        return this.header().locator(".poph-conv-head__avatar");
    }

    headerAvatarImage(): Locator {
        return this.header().locator(".poph-conv-head__avatar img");
    }

    headerActions(): Locator {
        return this.header().locator(".poph-conv-head__actions");
    }

    headerMoreButton(): Locator {
        return this.header().getByRole("button", { name: t("conversation.moreActions") });
    }

    headerMenuItem(label: string): Locator {
        return this.page.getByRole("menuitem", { name: label });
    }

    headerReopenButton(): Locator {
        return this.header().getByRole("button", { name: t("conversation.reopen"), exact: true });
    }

    panelToggleButton(): Locator {
        return this.header().locator(".poph-conv-head__panel");
    }

    openDetailsPanelButton(): Locator {
        return this.header().getByRole("button", { name: t("inbox.openDetailsPanel") });
    }

    closeDetailsPanelButton(): Locator {
        return this.header().getByRole("button", { name: t("inbox.closeDetailsPanel") });
    }

    controlStrip(): Locator {
        return this.conversationRegion().locator(".poph-conv-strip");
    }

    controlStripWithOwner(owner: ConversationOwner): Locator {
        return this.conversationRegion().locator(`.poph-conv-strip--${owner}`);
    }

    controlStripText(): Locator {
        return this.controlStrip().locator(".poph-conv-strip__text");
    }

    controlStripTitle(): Locator {
        return this.controlStrip().locator(".poph-conv-strip__text strong");
    }

    controlStripBadge(): Locator {
        return this.controlStrip().locator(".poph-conv-strip__badge");
    }

    controlStripAction(): Locator {
        return this.controlStrip().locator(".poph-conv-strip__cta");
    }

    takeOverNowButton(): Locator {
        const pattern = new RegExp(
            `${escapeRegExp(t("conversation.stripAiAction"))}|${escapeRegExp(t("conversation.stripQueuedAction"))}`,
        );
        return this.controlStrip().getByRole("button", { name: pattern });
    }

    handBackToAiButton(): Locator {
        return this.controlStrip().getByRole("button", {
            name: t("conversation.stripHumanAction"),
        });
    }

    composerForm(): Locator {
        return this.conversationRegion().locator("form.poph-conv-composer");
    }

    composerInput(): Locator {
        return this.conversationRegion().getByRole("textbox", {
            name: t("conversation.composerLabel"),
        });
    }

    composerSendButton(): Locator {
        return this.composerForm().locator(".poph-conv-composer__send");
    }

    composerHint(): Locator {
        return this.composerForm().locator(".poph-conv-composer__hint");
    }

    composerReopenHint(): Locator {
        return this.composerForm().getByText(t("conversation.composerReopenHint"));
    }

    composerAttachButton(): Locator {
        return this.composerForm().locator(".poph-conv-composer__attach");
    }

    composerFileInput(): Locator {
        return this.composerForm().locator('input[type="file"]');
    }

    composerEmojiButton(): Locator {
        return this.composerForm().locator(".poph-conv-composer__emoji");
    }

    composerConflict(): Locator {
        return this.composerForm().locator(".poph-conv-composer__conflict");
    }

    composerError(): Locator {
        return this.composerForm().locator(".poph-conv-composer__error");
    }

    reopenedAnnouncement(): Locator {
        return this.page.getByText(t("conversation.reopenedAnnouncement"));
    }

    async sendMessage(text: string): Promise<void> {
        await this.composerInput().fill(text);
        await this.composerSendButton().click();
    }

    timeline(): Locator {
        return this.conversationRegion().getByRole("list", {
            name: t("conversation.historyLabel"),
        });
    }

    timelineScroll(): Locator {
        return this.conversationRegion().locator(".poph-conv-scroll");
    }

    messages(): Locator {
        return this.timeline().locator("li.poph-conv-msg");
    }

    messageItem(text: string): Locator {
        return this.messages().filter({ has: this.page.getByText(text, { exact: true }) });
    }

    messageBubble(text: string): Locator {
        return this.messageItem(text);
    }

    bubbleByMessageId(messageId: string): Locator {
        return this.timeline().locator(
            `li.poph-conv-msg${attributeSelector("data-message-id", messageId)}`,
        );
    }

    bubbleText(text: string): Locator {
        return this.timeline().getByText(text, { exact: true });
    }

    incomingBubbles(): Locator {
        return this.timeline().locator("li.poph-conv-msg--in");
    }

    agentBubbles(): Locator {
        return this.timeline().locator("li.poph-conv-msg--agent");
    }

    humanBubbles(): Locator {
        return this.timeline().locator("li.poph-conv-msg--human");
    }

    bubbleFiles(text: string): Locator {
        return this.messageItem(text).locator(".poph-conv-msg__file-name");
    }

    bubbleFileName(text: string, fileName: string): Locator {
        return this.messageItem(text).locator(".poph-conv-msg__file-name", { hasText: fileName });
    }

    streamingIndicator(): Locator {
        return this.timeline().locator("li.poph-conv-msg--streaming");
    }

    typingIndicator(): Locator {
        return this.streamingIndicator();
    }

    systemLines(): Locator {
        return this.timeline().locator("li.poph-conv-system");
    }

    systemLine(text: string | RegExp): Locator {
        return this.systemLines().filter({
            has: this.page.locator(".poph-conv-system__text").filter({ hasText: text }),
        });
    }

    unreadDivider(): Locator {
        return this.conversationRegion().locator(".poph-conv-divider");
    }

    loadMoreMessagesButton(): Locator {
        return this.conversationRegion().getByRole("button", {
            name: t("conversation.loadMoreMessages"),
        });
    }

    reactTrigger(text: string): Locator {
        const template = t("conversation.reactions.triggerLabel", { author: "@@" });
        const pattern = new RegExp(`^${escapeRegExp(template).replace("@@", ".+")}$`);
        return this.messageItem(text).getByRole("button", { name: pattern });
    }

    reactionPill(text: string, emoji: string, count: number): Locator {
        const pattern = new RegExp(
            `${count} reactions: ${escapeRegExp(emoji)} ${count}\\. Open reactions`,
        );
        return this.messageItem(text).getByRole("button", { name: pattern });
    }

    anyReactionPill(text: string): Locator {
        return this.messageItem(text).getByRole("button", {
            name: /reactions:.*Open reactions/,
        });
    }

    reactionPillButton(text: string): Locator {
        return this.messageItem(text).locator(".poph-reaction-pill");
    }

    quickReactions(): Locator {
        return this.page.getByRole("toolbar", { name: t("conversation.reactions.quickBar") });
    }

    async openReactions(text: string): Promise<void> {
        await this.reactTrigger(text).click();
    }

    async chooseQuickReaction(emoji: string): Promise<void> {
        await this.quickReactions().getByRole("button", { name: emoji, exact: true }).click();
    }

    closeConfirmDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("conversation.closeConfirmTitle") });
    }

    closeConfirmButton(): Locator {
        return this.closeConfirmDialog().getByRole("button", {
            name: t("conversation.close"),
            exact: true,
        });
    }

    handbackConfirmDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("conversation.handbackConfirmTitle") });
    }

    handbackConfirmButton(): Locator {
        return this.handbackConfirmDialog().getByRole("button", {
            name: t("conversation.handback"),
            exact: true,
        });
    }

    assignDialog(): Locator {
        return this.page.getByRole("dialog", { name: t("conversation.assignTitle") });
    }

    assignSelect(): Locator {
        return this.assignDialog().getByLabel(t("conversation.assignResponsible"));
    }

    assignConfirmButton(): Locator {
        return this.assignDialog().getByRole("button", {
            name: t("conversation.confirmAction"),
        });
    }

    accessDenied(): Locator {
        return this.page.getByText(t("inbox.deniedTitle"));
    }

    panelDetailsTab(): Locator {
        return this.panel().getByRole("tab", { name: t("conversation.rightTabDetails") });
    }

    panelAssistantTab(): Locator {
        return this.panel().getByRole("tab", { name: t("conversation.rightTabPopBot") });
    }

    panelSection(key: Tx): Locator {
        return this.panel()
            .locator(".poph-inbox-panel__section")
            .filter({ has: this.page.getByRole("heading", { name: t(key) }) });
    }

    panelOwnerCard(): Locator {
        return this.panel().locator(".poph-inbox-panel__owner");
    }

    panelOwnerValue(): Locator {
        return this.panelOwnerCard().locator(".poph-inbox-panel__owner-value");
    }

    panelOwnerStatus(): Locator {
        return this.panelOwnerCard().locator(".poph-inbox-panel__owner-status");
    }

    panelOwnerAvatar(): Locator {
        return this.panelOwnerCard().locator("img");
    }

    panelDepartmentSelect(): Locator {
        return this.panel()
            .locator(".poph-inbox-panel__field")
            .filter({ has: this.page.getByText(t("inbox.filterDepartment"), { exact: true }) })
            .locator("select");
    }

    panelAssigneeSelect(): Locator {
        return this.panel()
            .locator(".poph-inbox-panel__field")
            .filter({ has: this.page.getByText(t("conversation.assignResponsible"), { exact: true }) })
            .locator("select");
    }

    panelCloseButton(): Locator {
        return this.panel().getByRole("button", { name: t("conversation.panelClose") });
    }

    panelReopenButton(): Locator {
        return this.panel().getByRole("button", { name: t("conversation.panelReopen") });
    }

    panelFactValue(labelKey: Tx): Locator {
        return this.panel()
            .locator(".poph-inbox-panel__fact")
            .filter({ has: this.page.locator("dt").filter({ hasText: t(labelKey) }) })
            .locator("dd");
    }

    panelContactPeer(): Locator {
        return this.panelFactValue("conversation.contactPeer");
    }

    panelContactChannel(): Locator {
        return this.panelFactValue("conversation.contactChannel");
    }

    panelContactStarted(): Locator {
        return this.panelFactValue("conversation.contactStarted");
    }

    panelSummary(): Locator {
        return this.panel().locator(".poph-inbox-panel__summary");
    }

    panelContextEmpty(): Locator {
        return this.panel().getByText(t("conversation.contextEmpty"));
    }

    panelAttachmentsEmpty(): Locator {
        return this.panel().getByText(t("conversation.attachmentsEmpty"));
    }

    panelAttachments(): Locator {
        return this.panel().locator("ul.poph-inbox-panel__files li.poph-inbox-panel__file");
    }

    panelAttachment(name: string): Locator {
        return this.panel().locator("li.poph-inbox-panel__file").filter({
            has: this.page.locator(".poph-inbox-panel__file-name", { hasText: name }),
        });
    }

    panelTechSection(): Locator {
        return this.panel().locator(".poph-inbox-panel__section--advanced");
    }

    panelTechConversationId(): Locator {
        return this.panelFactValue("conversation.techConversationId");
    }

    panelTechChannelAdapter(): Locator {
        return this.panelFactValue("conversation.techChannelAdapter");
    }

    panelTechOutbox(): Locator {
        return this.panelFactValue("conversation.techOutbox");
    }

    panelTechLastEventId(): Locator {
        return this.panelFactValue("conversation.techLastEventId");
    }

    internalRows(): Locator {
        return this.listRegion().locator("li.poph-conv-item--internal");
    }

    internalRow(title: string): Locator {
        return this.internalRows().filter({
            has: this.page.locator(".poph-conv-item__name", { hasText: title }),
        });
    }

    internalRowName(title: string): Locator {
        return this.internalRow(title).locator(".poph-conv-item__name");
    }

    internalRowPreview(title: string): Locator {
        return this.internalRow(title).locator(".poph-conv-item__preview");
    }

    internalRowUnread(title: string): Locator {
        return this.internalRow(title).locator(".poph-conv-item__unread");
    }

    internalRowTime(title: string): Locator {
        return this.internalRow(title).locator(".poph-conv-item__time");
    }

    internalThread(): Locator {
        return this.conversationRegion().locator(".poph-internal-conv");
    }

    internalTimeline(): Locator {
        return this.internalThread().getByRole("list", { name: t("internal.composerLabel") });
    }

    internalMessages(): Locator {
        return this.internalTimeline().locator("li.poph-conv-msg");
    }

    internalMessageItem(text: string): Locator {
        return this.internalMessages().filter({ has: this.page.getByText(text, { exact: true }) });
    }

    internalSystemLines(): Locator {
        return this.internalThread().locator("li.poph-internal-system");
    }

    internalSystemLine(text: string | RegExp): Locator {
        return this.internalSystemLines().filter({ hasText: text });
    }

    internalComposerInput(): Locator {
        return this.conversationRegion().getByRole("textbox", {
            name: t("internal.composerLabel"),
        });
    }

    internalComposerSendButton(): Locator {
        return this.composerForm().locator(".poph-conv-composer__send");
    }

    internalMarkReadButton(): Locator {
        return this.internalThread().getByRole("button", { name: t("internal.markAsRead") });
    }

    internalParticipantsButton(): Locator {
        return this.internalThread().getByRole("button", {
            name: t("internal.participantsButton"),
        });
    }

    internalUnavailable(): Locator {
        return this.page.getByText(t("internal.notFoundTitle"));
    }

    async sendInternalMessage(text: string): Promise<void> {
        await this.internalComposerInput().fill(text);
        await this.internalComposerSendButton().click();
    }
}
