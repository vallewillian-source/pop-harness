import { SofaButton } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import type { ConversationAbilities } from "./conversationData";

export type ConversationOwner = "human" | "ai" | "queue" | "closed";

export type ConversationControlStripProps = {
    owner: ConversationOwner;
    agentName: string;
    departmentName: string;
    abilities: ConversationAbilities;
    busy: boolean;
    onTakeover: () => void;
    onHandback: () => void;
    onReopen: () => void;
};

export function ConversationControlStrip({
    owner,
    agentName,
    departmentName,
    abilities,
    busy,
    onTakeover,
    onHandback,
    onReopen,
}: ConversationControlStripProps) {
    const { translate: t } = useI18n();
    const agent = agentName.trim() === "" ? t("inbox.ownerAiTag") : agentName.trim();
    const department =
        departmentName.trim() === "" ? t("inbox.allDepartments") : departmentName.trim();

    if (owner === "closed") {
        return (
            <div className="poph-conv-strip poph-conv-strip--closed" role="status">
                <span className="poph-conv-strip__badge">{t("inbox.ownerClosedTag")}</span>
                <p className="poph-conv-strip__text">{t("conversation.bannerClosed")}</p>
                {abilities.canReopen && (
                    <SofaButton
                        className="poph-conv-strip__cta"
                        variant="secondary"
                        size="sm"
                        loading={busy}
                        onClick={onReopen}
                    >
                        {t("conversation.reopen")}
                    </SofaButton>
                )}
            </div>
        );
    }

    if (owner === "human") {
        return (
            <div className="poph-conv-strip poph-conv-strip--human" role="status">
                <span className="poph-conv-strip__badge">{t("conversation.stripHumanBadge")}</span>
                <p className="poph-conv-strip__text">
                    <strong>{t("conversation.stripHumanTitle")}</strong>
                    {" · "}
                    {t("conversation.stripHumanBody", { agent: agent })}
                </p>
                {abilities.canHandback && (
                    <SofaButton
                        className="poph-conv-strip__cta"
                        variant="secondary"
                        size="sm"
                        loading={busy}
                        onClick={onHandback}
                    >
                        {t("conversation.handback")}
                    </SofaButton>
                )}
            </div>
        );
    }

    const queued = owner === "queue";
    return (
        <div
            className={`poph-conv-strip ${queued ? "poph-conv-strip--queue" : "poph-conv-strip--ai"}`}
            role="status"
        >
            <span className="poph-conv-strip__badge">
                {queued ? t("conversation.stripQueuedBadge") : t("conversation.stripAiBadge")}
            </span>
            <p className="poph-conv-strip__text">
                <strong>
                    {queued ? t("conversation.stripQueuedTitle") : t("conversation.stripAiTitle", { agent })}
                </strong>
                {" · "}
                {queued
                    ? t("conversation.stripQueuedBody", { agent, department })
                    : t("conversation.stripAiBody")}
            </p>
            {abilities.canTakeover && (
                <SofaButton
                    className="poph-conv-strip__cta"
                    variant="primary"
                    size="sm"
                    loading={busy}
                    onClick={onTakeover}
                >
                    {t("conversation.takeover")}
                </SofaButton>
            )}
        </div>
    );
}
