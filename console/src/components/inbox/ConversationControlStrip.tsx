import {
    IconUser,
    SofaAvatar,
    SofaButton,
    SofaStatusDot,
    type SofaStatusTone,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { AgentAvatar } from "../agents/AgentAvatar";
import type { ConversationAbilities } from "./conversationData";

export type ConversationOwner = "human" | "ai" | "queue" | "closed";

export type ConversationControlStripProps = {
    owner: ConversationOwner;
    agentName: string;
    actorName: string;
    departmentName: string;
    abilities: ConversationAbilities;
    busy: boolean;
    onTakeover: () => void;
    onHandback: () => void;
    devicePaused?: boolean;
    personal?: boolean;
    orgId?: string;
    agentId?: string | null;
    agentAvatarVersion?: string | null;
    agentAvatarBorderColor?: string | null;
    memberLabel?: string | null;
};

type OwnerVisual = {
    tone: SofaStatusTone;
    avatarName: string;
    identity: "clients" | "agents" | "members";
    badge: string;
    title: string;
    body: string;
};

export function ConversationControlStrip({
    owner,
    agentName,
    actorName,
    departmentName,
    abilities,
    busy,
    onTakeover,
    onHandback,
    devicePaused = false,
    personal = false,
    orgId = "",
    agentId = "",
    agentAvatarVersion,
    agentAvatarBorderColor,
    memberLabel,
}: ConversationControlStripProps) {
    const { translate: t } = useI18n();
    const noAssistant = agentId === null;
    const noAssistantLabel = memberLabel ?? t("inbox.noAssistant");
    const agent = noAssistant
        ? noAssistantLabel
        : agentName.trim() === ""
          ? t("inbox.ownerAiTag")
          : agentName.trim();
    const actor = actorName.trim() === "" ? t("conversation.stripHumanTitle") : actorName.trim();
    const department =
        departmentName.trim() === "" ? t("inbox.allDepartments") : departmentName.trim();
    const device = owner === "queue" && devicePaused && !noAssistant;

    const visuals: Record<ConversationOwner, OwnerVisual> = {
        human: {
            tone: "success",
            avatarName: actor,
            identity: "members",
            badge: t("conversation.stripHumanBadge"),
            title: t("conversation.stripHumanTitle"),
            body: noAssistant
                ? personal
                    ? ""
                    : noAssistantLabel
                : t("conversation.stripHumanBody", { agent: agent }),
        },
        ai: {
            tone: "info",
            avatarName: agent,
            identity: "agents",
            badge: noAssistant ? t("inbox.ownerUnassigned") : t("conversation.stripAiBadge"),
            title: noAssistant
                ? noAssistantLabel
                : t("conversation.stripAiTitle", { agent: agent }),
            body: noAssistant ? "" : t("conversation.stripAiBody"),
        },
        queue: device
            ? {
                  tone: "success",
                  avatarName: agent,
                  identity: "agents",
                  badge: t("conversation.stripHumanBadge"),
                  title: t("conversation.stripDeviceTitle"),
                  body: t("conversation.stripHumanBody", { agent: agent }),
              }
            : {
                  tone: "attention",
                  avatarName: agent,
                  identity: "agents",
                  badge: t("conversation.stripQueuedBadge"),
                  title: t("conversation.stripQueuedTitle"),
                  body: noAssistant
                      ? `${noAssistantLabel} · ${department}`
                      : t("conversation.stripQueuedBody", {
                            agent: agent,
                            department: department,
                        }),
              },
        closed: {
            tone: "muted",
            avatarName: actor,
            identity: "members",
            badge: t("inbox.ownerClosedTag"),
            title: noAssistant
                ? noAssistantLabel
                : t("conversation.stripClosedTitle"),
            body: "",
        },
    };

    const visual = visuals[owner];

    const action = personal
        ? null
        : owner === "human"
          ? abilities.canHandback &&
            !noAssistant && (
                <SofaButton
                    className="poph-conv-strip__cta"
                    variant="secondary"
                    size="sm"
                    loading={busy}
                    onClick={onHandback}
                >
                    {t("conversation.stripHumanAction")}
                </SofaButton>
            )
          : owner === "ai"
              ? abilities.canTakeover && (
                    <SofaButton
                        className="poph-conv-strip__cta"
                        variant="primary"
                        size="sm"
                        icon={<IconUser size={12} aria-hidden="true" />}
                        loading={busy}
                        onClick={onTakeover}
                    >
                        {t("conversation.stripAiAction")}
                    </SofaButton>
                )
              : owner === "queue"
                ? device ? (
                      <>
                          {abilities.canTakeover && (
                              <SofaButton
                                  className="poph-conv-strip__cta"
                                  variant="primary"
                                  size="sm"
                                  icon={<IconUser size={12} aria-hidden="true" />}
                                  loading={busy}
                                  onClick={onTakeover}
                              >
                                  {t("conversation.stripQueuedAction")}
                              </SofaButton>
                          )}
                          {abilities.canHandback && !noAssistant && (
                              <SofaButton
                                  className="poph-conv-strip__cta"
                                  variant="secondary"
                                  size="sm"
                                  loading={busy}
                                  onClick={onHandback}
                              >
                                  {t("conversation.stripHumanAction")}
                              </SofaButton>
                          )}
                      </>
                  ) : (
                      abilities.canTakeover && (
                          <SofaButton
                              className="poph-conv-strip__cta"
                              variant="primary"
                              size="sm"
                              icon={<IconUser size={12} aria-hidden="true" />}
                              loading={busy}
                              onClick={onTakeover}
                          >
                              {t("conversation.stripQueuedAction")}
                          </SofaButton>
                      )
                  )
                : null;

    return (
        <div
            className={`poph-conv-strip poph-conv-strip--${owner}${
                device ? " poph-conv-strip--device" : ""
            }`}
            role="status"
        >
            <SofaStatusDot tone={visual.tone} />
            {owner !== "closed" &&
                !(noAssistant && (owner === "ai" || owner === "queue")) &&
                (owner === "ai" || owner === "queue" ? (
                    <AgentAvatar
                        className="poph-conv-strip__avatar"
                        name={visual.avatarName}
                        size={28}
                        orgId={orgId}
                        agentId={agentId ?? ""}
                        avatarVersion={agentAvatarVersion}
                        borderColor={agentAvatarBorderColor}
                    />
                ) : (
                    <SofaAvatar
                        className="poph-conv-strip__avatar"
                        name={visual.avatarName}
                        size={28}
                        identity="members"
                    />
                ))}
            <p className="poph-conv-strip__text">
                <strong>{visual.title}</strong>
                {visual.body !== "" && <>{" · "}{visual.body}</>}
            </p>
            <span className="poph-conv-strip__badge">{visual.badge}</span>
            {action}
        </div>
    );
}
