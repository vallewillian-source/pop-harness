import { useState } from "react";
import { IconCheck, IconCopy, IconWorkflow, SofaIcon } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import type { AssistantResource } from "../../api/assistant";
import { AssistantResourceCard } from "./AssistantResourceCard";
import { AssistantMarkdown } from "./AssistantMarkdown";

export type AssistantActivityStep = {
    type: string;
    label: string;
};

export type AssistantChatMessage = {
    id: string;
    role: "user" | "assistant" | "system";
    text: string;
    createdAt: number;
    pending?: boolean;
    resources?: AssistantResource[];
    steps?: AssistantActivityStep[];
};

export type AssistantMessageProps = {
    message: AssistantChatMessage;
    activityOpen: boolean;
    onToggleActivity: () => void;
};

function BotMark() {
    return (
        <span className="poph-assistant__bot-mark" aria-hidden="true">
            <SofaIcon size={14}>
                <path d="M12 8V4H8" />
                <rect width="16" height="12" x="4" y="8" rx="2" />
                <path d="M2 14h2" />
                <path d="M20 14h2" />
                <path d="M15 13v2" />
                <path d="M9 13v2" />
            </SofaIcon>
        </span>
    );
}

async function copyText(text: string): Promise<boolean> {
    if (typeof navigator === "undefined" || navigator.clipboard === undefined) return false;
    try {
        await navigator.clipboard.writeText(text);
        return true;
    } catch {
        return false;
    }
}

export function AssistantMessage({
    message,
    activityOpen,
    onToggleActivity,
}: AssistantMessageProps) {
    const { translate: t, formatTime } = useI18n();
    const [copied, setCopied] = useState(false);

    if (message.role === "system") {
        return (
            <p
                className={
                    message.text.startsWith("✓")
                        ? "poph-assistant__system poph-assistant__system--applied"
                        : "poph-assistant__system"
                }
                role="status"
            >
                {message.text}
            </p>
        );
    }

    if (message.role === "user") {
        return (
            <article className="poph-assistant__message poph-assistant__message--user">
                <div className="poph-assistant__bubble">{message.text}</div>
                <p className="poph-assistant__message-meta">
                    {t("assistant.you")} · {formatTime(message.createdAt)}
                </p>
            </article>
        );
    }

    const steps = message.steps ?? [];
    const count = steps.length;
    const activityLabel =
        count === 1 ? t("assistant.activityOne") : t("assistant.activity", { count: count });

    const copy = async () => {
        const done = await copyText(message.text);
        if (!done) return;
        setCopied(true);
        window.setTimeout(() => setCopied(false), 1500);
    };

    return (
        <article className="poph-assistant__message poph-assistant__message--assistant">
            <header className="poph-assistant__message-head">
                <BotMark />
                <strong>{t("assistant.headerTitle")}</strong>
                <span className="poph-assistant__message-meta">{formatTime(message.createdAt)}</span>
            </header>
            {message.text !== "" && (
                <div className="poph-assistant__answer">
                    <AssistantMarkdown text={message.text} />
                </div>
            )}
            {message.pending === true && message.text === "" && (
                <span className="poph-assistant__typing" aria-label={t("assistant.headerTitle")}>
                    <i />
                    <i />
                    <i />
                </span>
            )}
            {message.resources !== undefined && message.resources.length > 0 && (
                <div className="poph-assistant__resources">
                    {message.resources.map((resource) => (
                        <AssistantResourceCard key={`${resource.kind}:${resource.ref}`} resource={resource} />
                    ))}
                </div>
            )}
            {message.text !== "" && (
                <div className="poph-assistant__message-actions">
                    <button type="button" className="poph-assistant__action" onClick={() => void copy()}>
                        {copied ? <IconCheck size={13} aria-hidden="true" /> : <IconCopy size={13} aria-hidden="true" />}
                        {copied ? t("assistant.copied") : t("assistant.copy")}
                    </button>
                    {count > 0 && (
                        <button
                            type="button"
                            className="poph-assistant__action"
                            aria-expanded={activityOpen}
                            onClick={onToggleActivity}
                        >
                            <IconWorkflow size={13} aria-hidden="true" />
                            {activityLabel}
                        </button>
                    )}
                </div>
            )}
            {activityOpen && count > 0 && (
                <div className="poph-assistant__activity" aria-label={t("assistant.activityTitle")}>
                    {steps.map((step, index) => (
                        <p key={`${step.type}-${index}`} className="poph-assistant__activity-step">
                            <span className="poph-assistant__activity-index">{index + 1}</span>
                            {step.label}
                        </p>
                    ))}
                </div>
            )}
        </article>
    );
}
