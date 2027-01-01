import { type ReactNode } from "react";
import { Link } from "react-router-dom";
import {
    IconArrowLeft,
    IconCheckCircle,
    IconClose,
    IconMoreHorizontal,
    IconRefresh,
    IconUsers,
    SofaAvatar,
    SofaButton,
    SofaIconButton,
    SofaMenu,
    SofaTag,
    type SofaMenuItemSpec,
} from "@sofacoding/sofa-ui";
import type { InboxConversation } from "../../api/inbox";
import { conversationContactAvatarVersion } from "../../api/avatars";
import { useAvatarSource } from "../../hooks/useAvatarSource";
import { useI18n } from "../../i18n";
import { formatPhone } from "../../i18n/format";
import { DepartmentAvatar } from "../departments/DepartmentAvatar";
import { conversationName, useMemberLineOwner } from "./inboxData";
import type { ConversationAbilities } from "./conversationData";
import type { ConversationOwner } from "./ConversationControlStrip";
import { PersonalTag } from "./PersonalTag";
import { useIsMobile } from "./responsive";

export type ConversationHeaderProps = {
    conversation: InboxConversation;
    channelLabel: string;
    departmentName: string;
    departmentId?: string | null;
    owner: ConversationOwner;
    abilities: ConversationAbilities;
    busy: boolean;
    panelToggle?: ReactNode;
    onHandback: () => void;
    onAssign: () => void;
    onClose: () => void;
    onMarkRead: () => void;
    onReopen: () => void;
    onTogglePanel?: () => void;
    backTo?: string;
};

function statusLabel(
    owner: ConversationOwner,
    t: ReturnType<typeof useI18n>["translate"],
): string {
    switch (owner) {
        case "queue":
            return t("inbox.statusQueued");
        case "human":
            return t("inbox.statusAssigned");
        case "ai":
            return t("inbox.statusWithAgent");
        case "closed":
            return t("inbox.statusClosed");
    }
}

export function ConversationHeader({
    conversation,
    channelLabel,
    departmentName,
    departmentId,
    owner,
    abilities,
    busy,
    panelToggle,
    onHandback,
    onAssign,
    onClose,
    onMarkRead,
    onReopen,
    onTogglePanel,
    backTo,
}: ConversationHeaderProps) {
    const { translate: t } = useI18n();
    const mobile = useIsMobile();
    const memberOwner = useMemberLineOwner(conversation);
    const memberLabel =
        memberOwner === null ? null : t("inbox.memberWhatsapp", { name: memberOwner.name });
    const avatarSrc = useAvatarSource({
        orgId: conversation.org_id,
        conversationId: conversation.id,
        kind: "contact",
        version: conversationContactAvatarVersion(conversation),
    });
    const orgId = conversation.org_id;
    const backTarget = backTo ?? `/orgs/${encodeURIComponent(orgId)}/inbox`;
    const name = conversationName(conversation);
    const resolvedDepartmentId = departmentId ?? conversation.target_department_id ?? "";
    const showDepartment = departmentName.trim() !== "";
    const closed = conversation.status === "closed";
    const personal = conversation.personal === true;
    const noAssistant = conversation.agent_id === null;
    const noAssistantLabel = memberLabel ?? t("inbox.noAssistant");
    const peer = formatPhone(conversation.external_peer);
    const subtitle = mobile
        ? [
              noAssistant && !personal ? noAssistantLabel : statusLabel(owner, t),
              departmentName.trim() === "" ? channelLabel : departmentName,
          ]
              .filter((value) => value.trim() !== "")
              .join(" · ")
        : [channelLabel, peer].filter((value) => value.trim() !== "").join(" · ");

    const menu: SofaMenuItemSpec[] = [];
    if (
        !personal &&
        (owner === "human" || owner === "queue") &&
        abilities.canHandback &&
        !noAssistant
    ) {
        menu.push({
            id: "handback",
            label: t("conversation.handback"),
            icon: <IconRefresh size={14} aria-hidden="true" />,
            disabled: busy,
            onSelect: onHandback,
        });
    }
    if (!personal && (abilities.canAssignSelf || abilities.canAssignOthers)) {
        menu.push({
            id: "assign",
            label: t("conversation.assign"),
            icon: <IconUsers size={14} aria-hidden="true" />,
            disabled: closed || busy,
            onSelect: onAssign,
        });
    }
    if (abilities.canMarkRead) {
        menu.push({
            id: "read",
            label: t("conversation.markAsRead"),
            icon: <IconCheckCircle size={14} aria-hidden="true" />,
            disabled: busy,
            onSelect: onMarkRead,
        });
    }
    if (abilities.canClose && !closed) {
        menu.push({
            id: "close",
            label: t("conversation.close"),
            icon: <IconClose size={14} aria-hidden="true" />,
            danger: true,
            disabled: busy,
            onSelect: onClose,
        });
    }

    const mobileMenu: SofaMenuItemSpec[] = [...menu];
    if (onTogglePanel !== undefined) {
        mobileMenu.push({
            id: "details",
            label: t("conversation.toggleRightPanel"),
            disabled: busy,
            onSelect: onTogglePanel,
        });
    }

    const primary =
        closed && abilities.canReopen ? (
            <SofaButton
                variant="primary"
                size="sm"
                icon={<IconRefresh size={14} aria-hidden="true" />}
                loading={busy}
                onClick={onReopen}
            >
                {t("conversation.reopen")}
            </SofaButton>
        ) : null;

    return (
        <header className="poph-conv-head">
            {mobile && (
                <Link
                    className="poph-conv-head__back"
                    to={backTarget}
                    aria-label={t("conversation.backToInbox")}
                >
                    <IconArrowLeft size={18} aria-hidden="true" />
                    <span className="poph-conv-head__back-label">
                        {t("conversation.backToInbox")}
                    </span>
                </Link>
            )}
            <div className="poph-conv-head__identity">
                <SofaAvatar
                    key={avatarSrc ?? "initials"}
                    name={name === "" ? "?" : name}
                    src={avatarSrc}
                    size={mobile ? 32 : 36}
                    className="poph-conv-head__avatar poph-avatar--plain"
                />
                <div className="poph-conv-head__texts">
                    <div className="poph-conv-head__titleline">
                        {showDepartment && (
                            <DepartmentAvatar
                                id={resolvedDepartmentId}
                                name={departmentName}
                                className="poph-conv-head__dept-seal"
                            />
                        )}
                        <h1 className="poph-conv-head__title">{name === "" ? "—" : name}</h1>
                        {!mobile && !personal && noAssistant && (
                            <SofaTag tier="quiet" className="poph-conv-head__tag">
                                {noAssistantLabel}
                            </SofaTag>
                        )}
                        {!mobile && channelLabel !== "" && (
                            <SofaTag tier="quiet" className="poph-conv-head__tag">
                                {channelLabel.toLocaleUpperCase()}
                            </SofaTag>
                        )}
                        {personal && <PersonalTag className="poph-conv-head__tag" />}
                        {!mobile && departmentName !== "" && (
                            <SofaTag tier="quiet" className="poph-conv-head__tag">
                                {departmentName.toLocaleUpperCase()}
                            </SofaTag>
                        )}
                    </div>
                    {subtitle !== "" && <p className="poph-conv-head__subtitle">{subtitle}</p>}
                </div>
            </div>
            {mobile ? (
                <div className="poph-conv-head__mobile-actions">
                    {primary}
                    {mobileMenu.length > 0 && (
                        <SofaMenu
                            className="poph-inbox-menu"
                            align="end"
                            label={t("conversation.moreActions")}
                            items={mobileMenu}
                            trigger={
                                <SofaIconButton
                                    className="poph-conv-head__more"
                                    label={t("conversation.moreActions")}
                                    size={28}
                                >
                                    <IconMoreHorizontal size={18} aria-hidden="true" />
                                </SofaIconButton>
                            }
                        />
                    )}
                </div>
            ) : (
                <div className="poph-conv-head__actions">
                    {primary}
                    {panelToggle}
                    {menu.length > 0 && (
                        <SofaMenu
                            align="end"
                            label={t("conversation.moreActions")}
                            items={menu}
                            trigger={
                                <SofaIconButton
                                    className="poph-conv-head__more"
                                    label={t("conversation.moreActions")}
                                    size={28}
                                >
                                    <IconMoreHorizontal size={16} aria-hidden="true" />
                                </SofaIconButton>
                            }
                        />
                    )}
                </div>
            )}
        </header>
    );
}
