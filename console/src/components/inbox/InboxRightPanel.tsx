import { useState } from "react";
import { SofaTabSwitcher } from "@sofacoding/sofa-ui";
import type { InboxConversation } from "../../api/inbox";
import { useI18n } from "../../i18n";
import { AssistantPanel, type AssistantPanelProps } from "../assistant";
import { conversationName } from "./inboxData";
import { conversationOwner } from "./conversationData";

type ConversationOwner = ReturnType<typeof conversationOwner>;

export type InboxRightPanelProps = {
    orgId: string;
    conversation: InboxConversation;
    channelLabel: string;
    departmentName: string;
    owner: ConversationOwner;
    onNavigate?: AssistantPanelProps["onNavigate"];
};

type RightTab = "details" | "bot";

export function InboxRightPanel({
    orgId,
    conversation,
    channelLabel,
    departmentName,
    owner,
    onNavigate,
}: InboxRightPanelProps) {
    const { translate: t, formatDate, formatTime } = useI18n();
    const [tab, setTab] = useState<RightTab>("details");
    const name = conversationName(conversation);

    const ownerLabel =
        owner === "ai"
            ? t("inbox.statusWithAgent")
            : owner === "human"
              ? t("inbox.statusAssigned")
              : owner === "queue"
                ? t("inbox.statusQueued")
                : t("inbox.statusClosed");

    return (
        <aside className="poph-inbox-right" aria-label={t("assistant.botTab")}>
            <SofaTabSwitcher
                tabs={[
                    { id: "details", label: t("assistant.detailsTab") },
                    { id: "bot", label: t("assistant.botTab") },
                ]}
                value={tab}
                onChange={(next) => setTab(next as RightTab)}
                label={t("assistant.botTab")}
                className="poph-inbox-right__tabs"
            />
            {tab === "details" ? (
                <div className="poph-inbox-right__details">
                    {name === "" ? (
                        <p className="poph-inbox-right__empty">{t("assistant.detailsEmpty")}</p>
                    ) : (
                        <dl className="poph-inbox-right__facts">
                            <div className="poph-inbox-right__fact">
                                <dt>{t("assistant.detailsContact")}</dt>
                                <dd>{name}</dd>
                            </div>
                            <div className="poph-inbox-right__fact">
                                <dt>{t("assistant.detailsChannel")}</dt>
                                <dd>{channelLabel}</dd>
                            </div>
                            <div className="poph-inbox-right__fact">
                                <dt>{t("assistant.detailsDepartment")}</dt>
                                <dd>{departmentName === "" ? t("inbox.allDepartments") : departmentName}</dd>
                            </div>
                            <div className="poph-inbox-right__fact">
                                <dt>{t("assistant.detailsStatus")}</dt>
                                <dd>{ownerLabel}</dd>
                            </div>
                            <div className="poph-inbox-right__fact">
                                <dt>{t("assistant.detailsAssignee")}</dt>
                                <dd>{conversation.assignee_id ?? t("inbox.unassigned")}</dd>
                            </div>
                            <div className="poph-inbox-right__fact">
                                <dt>{t("assistant.detailsStarted")}</dt>
                                <dd>
                                    {formatDate(conversation.created_at)} ·{" "}
                                    {formatTime(conversation.created_at)}
                                </dd>
                            </div>
                            {conversation.summary !== null && conversation.summary !== "" && (
                                <div className="poph-inbox-right__fact">
                                    <dt>{t("assistant.detailsSummary")}</dt>
                                    <dd>{conversation.summary}</dd>
                                </div>
                            )}
                        </dl>
                    )}
                </div>
            ) : (
                <div className="poph-inbox-right__bot">
                    <AssistantPanel
                        orgId={orgId}
                        variant="inbox"
                        routeId="inbox.conversation"
                        scope={`conversation:${conversation.id}`}
                        onNavigate={onNavigate}
                    />
                </div>
            )}
        </aside>
    );
}
