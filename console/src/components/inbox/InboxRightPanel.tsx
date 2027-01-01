import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
    IconCheck,
    IconClock,
    IconClose,
    IconCopy,
    IconDownload,
    SofaAvatar,
    SofaButton,
    SofaIconButton,
    SofaSelect,
    SofaTabSwitcher,
} from "@sofacoding/sofa-ui";
import { request } from "../../api/client";
import type { ConversationAttachment } from "../../api/conversation";
import { downloadAttachment, formatFileSize } from "../../api/conversationFiles";
import type { InboxConversation } from "../../api/inbox";
import type { Department } from "../../api/structure";
import { useI18n } from "../../i18n";
import { formatPhone } from "../../i18n/format";
import { useInboxPanelOptional, type InboxPanelTab } from "../../screens/inbox/InboxWorkspace";
import { AgentAvatar } from "../agents/AgentAvatar";
import { AssistantPanel, type AssistantPanelProps } from "../assistant";
import {
    conversationName,
    ownerKind,
    refreshInboxDepartments,
    sameActor,
    useInboxConversationReferences,
    useMemberLineOwner,
} from "./inboxData";
import {
    departmentMembers,
    membersPath,
    type MembersPage,
} from "./ConversationAssignDialog";
import {
    conversationOwner,
    type ConversationAbilities,
} from "./conversationData";
import { useConsoleAdvanced } from "../shell/mode";
import "../../styles/inbox-panel.css";

type RightTab = InboxPanelTab;
type ConversationOwner = ReturnType<typeof conversationOwner>;

function PanelAttachmentRow({
    orgId,
    conversationId,
    attachment,
}: {
    orgId: string;
    conversationId: string;
    attachment: ConversationAttachment;
}) {
    const { translate: t } = useI18n();
    const label = attachment.name ?? t("conversation.attachmentName");
    const size = formatFileSize(attachment.sizeBytes);
    const validId = attachment.id !== "" && !attachment.id.startsWith("attachment-");
    const [status, setStatus] = useState<"idle" | "downloading" | "error">(
        validId ? "idle" : "error",
    );
    const download = async () => {
        if (!validId || status === "downloading") return;
        setStatus("downloading");
        try {
            await downloadAttachment(orgId, conversationId, attachment.id, label);
            setStatus("idle");
        } catch {
            setStatus("error");
        }
    };
    return (
        <li className="poph-inbox-panel__file" data-state={status}>
            <span className="poph-inbox-panel__file-name" title={label}>
                {label}
            </span>
            {size !== "" && <span className="poph-inbox-panel__file-size">{size}</span>}
            {status === "error" ? (
                <>
                    <span
                        className="poph-inbox-panel__file-error"
                        role="alert"
                        title={t("conversation.files.downloadFailed", { name: label })}
                    >
                        {t("conversation.files.fileUnavailable")}
                    </span>
                    <SofaButton
                        variant="subtle"
                        size="sm"
                        className="poph-inbox-panel__retry"
                        onClick={() => void download()}
                    >
                        {t("conversation.files.retry")}
                    </SofaButton>
                </>
            ) : (
                <SofaIconButton
                    size={32}
                    className="poph-inbox-panel__download"
                    label={t("conversation.downloadAttachment")}
                    title={
                        status === "downloading"
                            ? t("conversation.files.downloading", { name: label })
                            : t("conversation.downloadAttachment")
                    }
                    loading={status === "downloading"}
                    onClick={() => void download()}
                >
                    <IconDownload size={13} aria-hidden="true" />
                </SofaIconButton>
            )}
        </li>
    );
}

export type InboxRightPanelProps = {
    orgId: string;
    conversation: InboxConversation;
    channelLabel: string;
    departments: Department[];
    owner: ConversationOwner;
    abilities: ConversationAbilities;
    actorId: string | null;
    attachments: ConversationAttachment[];
    busy: boolean;
    lastEventId: number | null;
    lastOutboxState: string | null;
    onClose: () => void;
    onReopen: () => void;
    onAssign: (actorId: string | null) => void;
    onTransferDepartment: (departmentId: string) => void;
    onNavigate?: AssistantPanelProps["onNavigate"];
    actorName?: string;
    viaNumber?: string;
};

function personLabel(id: string): string {
    return id.startsWith("user:") ? id.slice(5) : id;
}

export function InboxRightPanel({
    orgId,
    conversation,
    channelLabel,
    departments,
    owner,
    abilities,
    actorId,
    attachments,
    busy,
    lastEventId,
    lastOutboxState,
    onClose,
    onReopen,
    onAssign,
    onTransferDepartment,
    onNavigate,
    actorName = "",
    viaNumber,
}: InboxRightPanelProps) {
    const { translate: t, formatDate, formatTime } = useI18n();
    useInboxConversationReferences(orgId, conversation);
    const memberOwner = useMemberLineOwner(conversation);
    const memberLabel =
        memberOwner === null ? null : t("inbox.memberWhatsapp", { name: memberOwner.name });
    const panel = useInboxPanelOptional();
    const [localTab, setLocalTab] = useState<RightTab>("details");
    const tab = panel?.tab ?? localTab;
    const setTab = panel?.setTab ?? setLocalTab;
    const [members, setMembers] = useState<string[]>([]);
    const [copied, setCopied] = useState(false);
    const advanced = useConsoleAdvanced();
    const kind = ownerKind(conversation, actorId);
    const closed = owner === "closed";
    const personal = conversation.personal === true;
    const assignee = conversation.assignee_id ?? "";
    const contactName = conversationName(conversation);
    const peer = formatPhone(conversation.external_peer);
    const membersSeq = useRef(0);
    const membersPending = useRef(false);
    const loadMembers = useCallback(() => {
        const seq = membersSeq.current + 1;
        membersSeq.current = seq;
        if (!abilities.canAssignOthers) {
            membersPending.current = false;
            setMembers([]);
            return;
        }
        membersPending.current = true;
        request<MembersPage>(membersPath(orgId))
            .then((page) => {
                if (membersSeq.current !== seq) return;
                membersPending.current = false;
                setMembers(departmentMembers(page, conversation.target_department_id));
            })
            .catch(() => {
                if (membersSeq.current !== seq) return;
                membersPending.current = false;
                setMembers([]);
            });
    }, [orgId, abilities.canAssignOthers, conversation.target_department_id]);

    useEffect(() => {
        loadMembers();
        return () => {
            membersSeq.current += 1;
            membersPending.current = false;
        };
    }, [loadMembers]);

    const refreshMembersOnOpen = () => {
        if (membersPending.current) return;
        loadMembers();
    };

    const refreshDepartmentOptionsOnOpen = () => {
        refreshMembersOnOpen();
        refreshInboxDepartments(orgId);
    };

    const assigneeOptions = useMemo(() => {
        const options: Array<{ value: string; label: string }> = [];
        const isSelf = (id: string) => actorId !== null && sameActor(id, actorId);
        if (actorId !== null) {
            const value = assignee !== "" && isSelf(assignee) ? assignee : actorId;
            options.push({ value, label: t("conversation.assignSelf") });
        }
        if (assignee !== "" && !isSelf(assignee) && !members.some((m) => sameActor(m, assignee))) {
            const label =
                memberOwner !== null && sameActor(assignee, memberOwner.actorId)
                    ? memberOwner.name
                    : personLabel(assignee);
            options.push({ value: assignee, label });
        }
        for (const member of members) {
            if (isSelf(member) || options.some((option) => sameActor(option.value, member))) continue;
            const label =
                memberOwner !== null && sameActor(member, memberOwner.actorId)
                    ? memberOwner.name
                    : personLabel(member);
            options.push({ value: member, label });
        }
        return options;
    }, [actorId, assignee, memberOwner, members, t]);

    const agentName = conversation.agent_name?.trim() ?? "";
    const noAssistant = conversation.agent_id === null;
    const departmentName =
        departments.find((department) => department.id === conversation.target_department_id)
            ?.name ?? "";

    const ownerView = (): {
        title: string;
        status: string;
        avatar: { name: string; identity: "agents" | "members" } | null;
        tone: "queue" | "closed" | null;
    } => {
        if (memberOwner !== null) {
            return {
                title: memberOwner.name,
                status: memberLabel ?? t("inbox.memberWhatsapp", { name: memberOwner.name }),
                avatar: { name: memberOwner.name, identity: "members" },
                tone: null,
            };
        }
        switch (kind) {
            case "human-you":
                return {
                    title: t("conversation.ownerYou"),
                    status: noAssistant
                        ? t("inbox.noAssistant")
                        : t("conversation.ownerHumanStatus"),
                    avatar: {
                        name: actorName.trim() === "" ? t("conversation.ownerYou") : actorName,
                        identity: "members",
                    },
                    tone: null,
                };
            case "human-other": {
                const who = assignee === "" ? t("inbox.ownerHumanLineFallback") : personLabel(assignee);
                return {
                    title: who,
                    status: noAssistant
                        ? t("inbox.noAssistant")
                        : t("conversation.ownerHumanStatus"),
                    avatar: { name: who, identity: "members" },
                    tone: null,
                };
            }
            case "ai": {
                const who = noAssistant
                    ? t("inbox.noAssistant")
                    : agentName === ""
                      ? t("conversation.ownerAiName")
                      : agentName;
                return {
                    title: who,
                    status: noAssistant
                        ? departmentName === ""
                            ? t("conversation.ownerQueueStatusAny")
                            : t("conversation.ownerQueueStatus", { department: departmentName })
                        : t("conversation.ownerAiStatus"),
                    avatar: noAssistant ? null : { name: who, identity: "agents" },
                    tone: noAssistant ? "queue" : null,
                };
            }
            case "queue":
                return {
                    title: noAssistant
                        ? t("inbox.noAssistant")
                        : t("conversation.ownerQueue"),
                    status:
                        departmentName === ""
                            ? t("conversation.ownerQueueStatusAny")
                            : t("conversation.ownerQueueStatus", { department: departmentName }),
                    avatar: null,
                    tone: "queue",
                };
            case "closed":
                return {
                    title: noAssistant
                        ? t("inbox.noAssistant")
                        : t("conversation.ownerClosed"),
                    status: t("conversation.ownerClosedStatus"),
                    avatar: null,
                    tone: "closed",
                };
        }
    };
    const ownerInfo = ownerView();

    const copyConversationId = async () => {
        try {
            const clipboard = globalThis.navigator?.clipboard;
            if (clipboard === undefined) return;
            await clipboard.writeText(conversation.id);
            setCopied(true);
        } catch {
            setCopied(false);
        }
    };

    const summary = conversation.summary?.trim() ?? "";
    const hasSummary = summary !== "";
    const channelLine =
        channelLabel === "" ? conversation.channel : channelLabel;
    const viaLine =
        viaNumber === undefined || viaNumber === ""
            ? ""
            : t("inbox.viaNumber", { phone: viaNumber });

    return (
        <aside
            className="poph-inbox-panel"
            data-mode={advanced ? "advanced" : "essential"}
            aria-label={t("conversation.rightTabDetails")}
        >
            <header className="poph-inbox-panel__head">
                <SofaTabSwitcher
                    tabs={[
                        { id: "details", label: t("conversation.rightTabDetails") },
                        { id: "assistant", label: t("assistant.headerTitle") },
                    ]}
                    value={tab}
                    onChange={(next) => setTab(next as RightTab)}
                    label={t("conversation.rightTabDetails")}
                    className="poph-inbox-panel__tabs"
                />
                <div className="poph-inbox-panel__controls">
                    {panel !== null && (
                        <SofaIconButton
                            size={28}
                            label={t("conversation.collapsePanel")}
                            onClick={panel.closePanel}
                        >
                            <IconClose size={16} aria-hidden="true" />
                        </SofaIconButton>
                    )}
                </div>
            </header>

            {tab === "details" ? (
                <div className="poph-inbox-panel__details">
                    <section className="poph-inbox-panel__section">
                        <h3 className="poph-inbox-panel__title">
                            {t("conversation.sectionControl")}
                        </h3>
                        <div className="poph-inbox-panel__owner" data-kind={kind}>
                            {ownerInfo.avatar !== null ? (
                                ownerInfo.avatar.identity === "agents" ? (
                                    <AgentAvatar
                                        name={ownerInfo.avatar.name}
                                        size={32}
                                        orgId={orgId}
                                        agentId={conversation.agent_id ?? ""}
                                        avatarVersion={conversation.agent_avatar_version}
                                        borderColor={conversation.agent_avatar_border_color}
                                    />
                                ) : (
                                    <SofaAvatar
                                        name={ownerInfo.avatar.name}
                                        size={32}
                                        identity={ownerInfo.avatar.identity}
                                    />
                                )
                            ) : (
                                <span
                                    className={`poph-inbox-panel__owner-icon poph-inbox-panel__owner-icon--${ownerInfo.tone}`}
                                    aria-hidden="true"
                                >
                                    {ownerInfo.tone === "queue" ? (
                                        <IconClock size={16} />
                                    ) : (
                                        <IconCheck size={16} />
                                    )}
                                </span>
                            )}
                            <div className="poph-inbox-panel__owner-texts">
                                <span className="poph-inbox-panel__owner-value">{ownerInfo.title}</span>
                                <span className="poph-inbox-panel__owner-status">{ownerInfo.status}</span>
                            </div>
                        </div>

                        {!closed && !personal && (
                            <div className="poph-inbox-panel__transfer">
                                <h4 className="poph-inbox-panel__subtitle">
                                    {t("conversation.transferTitle")}
                                </h4>
                                <label className="poph-inbox-panel__field">
                                    <span>{t("inbox.filterDepartment")}</span>
                                    <SofaSelect
                                        value={conversation.target_department_id ?? ""}
                                        disabled={busy || !abilities.canTakeover}
                                        onFocus={refreshDepartmentOptionsOnOpen}
                                        onPointerDown={refreshDepartmentOptionsOnOpen}
                                        onChange={(event) => {
                                            const next = event.target.value;
                                            if (next !== (conversation.target_department_id ?? "")) {
                                                onTransferDepartment(next);
                                            }
                                        }}
                                    >
                                        <option value="">{t("conversation.departmentNone")}</option>
                                        {departments.map((department) => (
                                            <option value={department.id} key={department.id}>
                                                {department.name}
                                            </option>
                                        ))}
                                    </SofaSelect>
                                </label>

                                <label className="poph-inbox-panel__field">
                                    <span>{t("conversation.assignResponsible")}</span>
                                    <SofaSelect
                                        value={assignee}
                                        disabled={
                                            busy ||
                                            !(abilities.canAssignSelf || abilities.canAssignOthers)
                                        }
                                        onFocus={refreshMembersOnOpen}
                                        onPointerDown={refreshMembersOnOpen}
                                        onChange={(event) => {
                                            const next = event.target.value;
                                            if (next !== assignee) {
                                                onAssign(next === "" ? null : next);
                                            }
                                        }}
                                    >
                                        <option value="">{t("conversation.assignNone")}</option>
                                        {assigneeOptions.map((option) => (
                                            <option value={option.value} key={option.value}>
                                                {option.label}
                                            </option>
                                        ))}
                                    </SofaSelect>
                                </label>
                            </div>
                        )}

                        {((!closed && abilities.canClose) || (closed && abilities.canReopen)) && (
                            <div className="poph-inbox-panel__actions">
                                {closed ? (
                                    <SofaButton
                                        variant="secondary"
                                        size="sm"
                                        disabled={busy}
                                        onClick={onReopen}
                                    >
                                        {t("conversation.panelReopen")}
                                    </SofaButton>
                                ) : (
                                    <SofaButton
                                        variant="subtle"
                                        size="sm"
                                        className="poph-inbox-panel__close"
                                        disabled={busy}
                                        onClick={onClose}
                                    >
                                        {t("conversation.panelClose")}
                                    </SofaButton>
                                )}
                            </div>
                        )}
                    </section>

                    <section className="poph-inbox-panel__section">
                        <h3 className="poph-inbox-panel__title">
                            {t("conversation.sectionContact")}
                        </h3>
                        <dl className="poph-inbox-panel__facts">
                            <div className="poph-inbox-panel__fact">
                                <dt>{t("conversation.contactName")}</dt>
                                <dd>{contactName}</dd>
                            </div>
                            <div className="poph-inbox-panel__fact">
                                <dt>{t("conversation.contactPeer")}</dt>
                                <dd>{peer === "" ? "—" : peer}</dd>
                            </div>
                            <div className="poph-inbox-panel__fact">
                                <dt>{t("conversation.contactChannel")}</dt>
                                <dd>
                                    {viaLine === "" ? channelLine : `${channelLine} · ${viaLine}`}
                                </dd>
                            </div>
                            <div className="poph-inbox-panel__fact">
                                <dt>{t("conversation.contactStarted")}</dt>
                                <dd>
                                    {formatDate(conversation.created_at)} ·{" "}
                                    {formatTime(conversation.created_at)}
                                </dd>
                            </div>
                        </dl>
                    </section>

                    <section className="poph-inbox-panel__section">
                        <h3 className="poph-inbox-panel__title">
                            {t("conversation.sectionContext")}
                        </h3>
                        {!hasSummary && attachments.length === 0 ? (
                            <p className="poph-inbox-panel__empty">
                                {t("conversation.contextEmpty")}
                            </p>
                        ) : (
                            <>
                                {hasSummary && (
                                    <p className="poph-inbox-panel__summary">{summary}</p>
                                )}
                                {attachments.length === 0 ? (
                                    <p className="poph-inbox-panel__empty">
                                        {t("conversation.attachmentsEmpty")}
                                    </p>
                                ) : (
                                    <ul className="poph-inbox-panel__files">
                                        {attachments.map((attachment, index) => (
                                            <PanelAttachmentRow
                                                key={`${attachment.id}-${index}`}
                                                orgId={orgId}
                                                conversationId={conversation.id}
                                                attachment={attachment}
                                            />
                                        ))}
                                    </ul>
                                )}
                            </>
                        )}
                    </section>

                    {advanced && (
                        <section className="poph-inbox-panel__section poph-inbox-panel__section--advanced">
                            <h3 className="poph-inbox-panel__title">
                                {t("conversation.sectionTechDelivery")}
                            </h3>
                            <dl className="poph-inbox-panel__facts">
                                <div className="poph-inbox-panel__fact">
                                    <dt>{t("conversation.techConversationId")}</dt>
                                    <dd className="poph-inbox-panel__technical">
                                        <code>{conversation.id}</code>
                                        <SofaIconButton
                                            size={24}
                                            label={
                                                copied
                                                    ? t("conversation.copiedValue")
                                                    : t("conversation.copyValue")
                                            }
                                            title={t("conversation.copyConversationId")}
                                            onClick={() => void copyConversationId()}
                                        >
                                            <IconCopy size={13} aria-hidden="true" />
                                        </SofaIconButton>
                                    </dd>
                                </div>
                                <div className="poph-inbox-panel__fact">
                                    <dt>{t("conversation.techChannelAdapter")}</dt>
                                    <dd className="poph-inbox-panel__technical">
                                        <code>{conversation.channel}</code>
                                    </dd>
                                </div>
                                <div className="poph-inbox-panel__fact">
                                    <dt>{t("conversation.techOutbox")}</dt>
                                    <dd className="poph-inbox-panel__technical">
                                        <code>{lastOutboxState ?? "—"}</code>
                                        {lastOutboxState === null && (
                                            <span className="poph-inbox-panel__note">
                                                {t("conversation.techOutboxUnavailable")}
                                            </span>
                                        )}
                                    </dd>
                                </div>
                                <div className="poph-inbox-panel__fact">
                                    <dt>{t("conversation.techLastEventId")}</dt>
                                    <dd className="poph-inbox-panel__technical">
                                        <code>{lastEventId ?? "—"}</code>
                                    </dd>
                                </div>
                            </dl>
                        </section>
                    )}
                </div>
            ) : (
                <div className="poph-inbox-panel__assistant">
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
