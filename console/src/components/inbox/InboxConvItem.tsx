import type { CSSProperties } from "react";
import { Link } from "react-router-dom";
import {
    IconBot,
    IconCheck,
    IconClock,
    IconUser,
    SofaAvatar,
    SofaButton,
    SofaCountChip,
    initialsFrom,
} from "@sofacoding/sofa-ui";
import { useAgentAvatarSource } from "../../api/agentAvatars";
import type { InboxConversation } from "../../api/inbox";
import { conversationContactAvatarVersion } from "../../api/avatars";
import { useAvatarSource } from "../../hooks/useAvatarSource";
import { useI18n } from "../../i18n";
import type { Locale } from "../../i18n/types";
import { messagePreviewText } from "../../media/mediaText";
import { agentRingAccent } from "../agents/agentAvatarColors";
import { PersonalTag } from "./PersonalTag";
import {
    channelKey,
    compactDuration,
    compactStamp,
    conversationName,
    conversationTimestamp,
    ownerKind,
    useMemberLineOwner,
    waitingMinutes,
    type InboxOwnerKind,
} from "./inboxData";

const OWNER_CLASS: Record<InboxOwnerKind, string> = {
    "human-you": "mine",
    "human-other": "human",
    ai: "ai",
    queue: "queue",
    closed: "closed",
};

export type InboxConvItemProps = {
    conversation: InboxConversation;
    actorId: string | null;
    actorName: string;
    departmentName?: string;
    now: number;
    selected?: boolean;
    keyboardActive?: boolean;
    typing?: boolean;
    assuming?: boolean;
    onAssume?: (conversation: InboxConversation) => void;
    onContextMenu?: (
        conversation: InboxConversation,
        point: { x: number; y: number },
        target: HTMLElement,
    ) => boolean;
    viaNumber?: string;
    to?: string;
    memberLabel?: string;
};

type OwnerAvatarSpec =
    | {
          kind: "agent";
          name: string;
          orgId: string;
          agentId: string;
          version: string | null | undefined;
          borderColor: string | null | undefined;
      }
    | {
          kind: "member";
          name: string;
      };

type Translate = ReturnType<typeof useI18n>["translate"];

function previewAuthor(
    conversation: InboxConversation,
    actorName: string,
    t: Translate,
    noAssistantLabel: string,
    locale: Locale,
): { author: string | null; text: string } {
    const last = conversation.last_message;
    const text = messagePreviewText(
        { text: last?.text ?? "", media: last?.media ?? null },
        locale,
    );
    if (text === "") {
        const summary = conversation.summary?.trim() ?? "";
        return { author: null, text: summary === "" ? t("inbox.noPreview") : summary };
    }
    const origin = last?.origin ?? "client";
    if (origin === "device") return { author: t("conversation.authorDevice"), text };
    if (origin === "client" || origin === "system") return { author: null, text };
    if (origin === "agent") {
        if (conversation.agent_id === null) {
            return { author: noAssistantLabel, text };
        }
        const name =
            last?.author_name?.trim() ||
            conversation.agent?.name?.trim() ||
            conversation.agent_name?.trim() ||
            "";
        return {
            author: name === "" ? t("inbox.ownerAiFallback") : name,
            text,
        };
    }
    const author = last?.author_name?.trim() ?? "";
    if (author === "") return { author: null, text };
    if (actorName.trim() !== "" && author === actorName.trim()) {
        return { author: t("inbox.previewYou"), text };
    }
    return { author, text };
}

export function InboxConvItem({
    conversation,
    actorId,
    actorName,
    departmentName,
    now,
    selected = false,
    keyboardActive = false,
    typing = false,
    assuming = false,
    onAssume,
    onContextMenu,
    viaNumber,
    to: linkTo,
    memberLabel: memberLabelOverride,
}: InboxConvItemProps) {
    const { translate: t, locale } = useI18n();
    const memberOwner = useMemberLineOwner(conversation);
    const memberLabel =
        memberLabelOverride ??
        (memberOwner === null ? null : t("inbox.memberWhatsapp", { name: memberOwner.name }));
    const avatarSrc = useAvatarSource({
        orgId: conversation.org_id,
        conversationId: conversation.id,
        kind: "contact",
        version: conversationContactAvatarVersion(conversation),
    });
    const owner = ownerKind(conversation, actorId);
    const name = conversationName(conversation);
    const at = conversationTimestamp(conversation);
    const unread = conversation.unread ?? 0;
    const channel = channelKey(conversation.channel);
    const channelName = channel === null ? conversation.channel : t(channel);
    const viaLine =
        viaNumber === undefined || viaNumber === ""
            ? ""
            : t("inbox.viaNumber", { phone: viaNumber });
    const noAssistant = conversation.agent_id === null;
    const noAssistantLabel = memberLabel ?? t("inbox.noAssistant");
    const preview = previewAuthor(conversation, actorName, t, noAssistantLabel, locale);
    const agentName = noAssistant
        ? noAssistantLabel
        : conversation.agent?.name?.trim() ||
          conversation.agent_name?.trim() ||
          t("inbox.ownerAiFallback");
    const assigneeName =
        conversation.assignee?.name?.trim() ||
        (owner === "human-you" ? actorName.trim() : "");
    const closedBy =
        conversation.closed_by?.name?.trim() || conversation.closed_by_name?.trim() || "";
    const waiting = owner === "queue" ? waitingMinutes(conversation, now) : null;
    const ownerLine = ownerWord(
        owner,
        agentName,
        assigneeName,
        waiting,
        closedBy,
        noAssistant,
        noAssistantLabel,
        t,
    );
    let ownerAvatar: OwnerAvatarSpec | null = null;
    if (owner === "ai") {
        if (!noAssistant && conversation.agent_id !== null) {
            ownerAvatar = {
                kind: "agent",
                name: agentName,
                orgId: conversation.org_id,
                agentId: conversation.agent_id,
                version: conversation.agent_avatar_version,
                borderColor: conversation.agent_avatar_border_color,
            };
        } else if (noAssistant && memberOwner !== null) {
            ownerAvatar = { kind: "member", name: memberOwner.name };
        }
    } else if (owner === "human-you" || owner === "human-other") {
        const ownerName =
            assigneeName.trim() !== ""
                ? assigneeName
                : owner === "human-you"
                  ? actorName.trim()
                  : (conversation.assignee_id?.trim() ?? "");
        ownerAvatar = ownerName === "" ? null : { kind: "member", name: ownerName };
    }
    const details = [ownerLine, channelName, viaLine, departmentName]
        .filter((value): value is string => value !== undefined && value !== "")
        .join(" · ");
    const to =
        linkTo ??
        `/orgs/${encodeURIComponent(conversation.org_id)}/inbox/${encodeURIComponent(
            conversation.id,
        )}`;
    const canAssume = owner === "queue" && onAssume !== undefined;
    const needsYou = owner === "queue" || owner === "human-you";
    const showTyping = owner === "ai" && typing;
    const liClassName = [
        "poph-conv-item",
        `poph-conv-item--${OWNER_CLASS[owner]}`,
        selected ? "poph-conv-item--selected" : "",
        keyboardActive ? "poph-conv-item--cursor" : "",
        unread > 0 ? "poph-conv-item--unread" : "poph-conv-item--read",
        canAssume ? "poph-conv-item--assumable" : "",
    ]
        .filter((value) => value !== "")
        .join(" ");

    return (
        <li
            className={liClassName}
            data-conversation-id={conversation.id}
            onContextMenu={(event) => {
                if (onContextMenu === undefined) return;
                const handled = onContextMenu(
                    conversation,
                    { x: event.clientX, y: event.clientY },
                    event.currentTarget,
                );
                if (handled) event.preventDefault();
            }}
        >
            <Link
                to={to}
                className="poph-conv-item__row"
                title={details}
                aria-label={t("inbox.openConversation", {
                    name: name === "" ? "?" : name,
                })}
                aria-description={details}
                aria-current={selected ? "page" : undefined}
            >
                <span className="poph-conv-item__avatarwrap">
                    <SofaAvatar
                        key={avatarSrc ?? "initials"}
                        name={name === "" ? "?" : name}
                        src={avatarSrc}
                        size={32}
                        className="poph-conv-item__avatar poph-avatar--plain"
                    />
                    <OwnerBadge owner={owner} hasAssistant={!noAssistant} />
                </span>
                <span className="poph-conv-item__body">
                    <span className="poph-conv-item__line">
                        <span className="poph-conv-item__name">
                            {name === "" ? "—" : name}
                        </span>
                        {conversation.personal === true && (
                            <PersonalTag className="poph-conv-item__personal" />
                        )}
                        {ownerAvatar !== null && <OwnerAvatar spec={ownerAvatar} />}
                        {waiting !== null ? (
                            <span className="poph-conv-item__wait">
                                <IconClock size={11} aria-hidden="true" />
                                {compactDuration(waiting, t)}
                            </span>
                        ) : (
                            <time className="poph-conv-item__time">
                                {compactStamp(at, now, t)}
                            </time>
                        )}
                    </span>
                    <span className="poph-conv-item__line poph-conv-item__previewline">
                        {showTyping ? (
                            <span className="poph-conv-item__typing">
                                {t("inbox.typingNamed", { name: agentName })}
                            </span>
                        ) : (
                            <span className="poph-conv-item__preview">
                                {preview.author !== null && (
                                    <span className="poph-conv-item__author">
                                        {preview.author}:{" "}
                                    </span>
                                )}
                                {preview.text}
                            </span>
                        )}
                        {unread > 0 && (
                            <SofaCountChip
                                className={
                                    needsYou
                                        ? "poph-conv-item__unread poph-conv-item__unread--attention"
                                        : "poph-conv-item__unread"
                                }
                            >
                                {unread}
                            </SofaCountChip>
                        )}
                    </span>
                    {memberLabel !== null && (
                        <span className="poph-conv-item__via poph-conv-item__member">
                            {memberLabel}
                        </span>
                    )}
                    {viaLine !== "" && (
                        <span className="poph-conv-item__via">{viaLine}</span>
                    )}
                </span>
            </Link>
            {canAssume && (
                <SofaButton
                    variant="primary"
                    size="sm"
                    className="poph-conv-item__assume"
                    loading={assuming}
                    onClick={() => onAssume(conversation)}
                >
                    {t("inbox.assume")}
                </SofaButton>
            )}
        </li>
    );
}

function OwnerAvatar({ spec }: { spec: OwnerAvatarSpec }) {
    const isAgent = spec.kind === "agent";
    const src = useAgentAvatarSource(
        isAgent ? spec.orgId : "",
        isAgent ? spec.agentId : "",
        isAgent ? spec.version : null,
    );
    const accent = isAgent
        ? agentRingAccent(spec.borderColor)
        : "var(--pop-identity-members)";
    const style = { "--pop-screen-identity": accent } as CSSProperties;
    return (
        <span
            className={`poph-conv-item__owner-avatar poph-conv-item__owner-avatar--${spec.kind}`}
            style={style}
            aria-hidden="true"
        >
            {src !== null ? (
                <img src={src} alt="" />
            ) : (
                <span className="poph-conv-item__owner-avatar__initials">
                    {initialsFrom(spec.name)}
                </span>
            )}
        </span>
    );
}

function OwnerBadge({ owner, hasAssistant }: { owner: InboxOwnerKind; hasAssistant: boolean }) {
    if (owner === "queue") return null;
    if (owner === "ai" && !hasAssistant) return null;
    const className = `poph-conv-item__badge poph-conv-item__badge--${OWNER_CLASS[owner]}`;
    const icon =
        owner === "ai" ? (
            <IconBot size={10} />
        ) : owner === "closed" ? (
            <IconCheck size={10} />
        ) : (
            <IconUser size={10} />
        );
    return (
        <span className={className} aria-hidden="true">
            {icon}
        </span>
    );
}

function ownerWord(
    owner: InboxOwnerKind,
    agentName: string,
    assigneeName: string,
    waiting: number | null,
    closedBy: string,
    noAssistant: boolean,
    noAssistantLabel: string,
    t: Translate,
): string {
    switch (owner) {
        case "ai":
            return noAssistant
                ? noAssistantLabel
                : t("inbox.ownerAiLine", { name: agentName });
        case "human-you":
            return t("inbox.ownerYouLine");
        case "human-other":
            return assigneeName === ""
                ? t("inbox.ownerHumanLineFallback")
                : t("inbox.ownerHumanLine", { name: assigneeName });
        case "queue":
            return waiting === null
                ? t("inbox.ownerQueueTag")
                : t("inbox.waitingFor", { duration: compactDuration(waiting, t) });
        case "closed":
            return closedBy === ""
                ? t("inbox.ownerClosedLine")
                : t("inbox.ownerClosedBy", { name: closedBy });
    }
}
