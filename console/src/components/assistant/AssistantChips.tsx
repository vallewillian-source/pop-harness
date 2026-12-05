import { useMemo } from "react";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";

type Suggestion = {
    id: string;
    label: string;
    prompt: string;
};

function suggestionsFor(routeId: string, t: (key: TranslationKey) => string): Suggestion[] {
    switch (routeId) {
        case "inbox.conversation":
            return [
                {
                    id: "reply",
                    label: t("assistant.suggestionSuggestReply"),
                    prompt: t("assistant.suggestionReplyDraft"),
                },
                {
                    id: "summarize",
                    label: t("assistant.suggestionSummarize"),
                    prompt: t("assistant.suggestionSummarize"),
                },
            ];
        case "agents.instructions":
        case "agents.list":
            return [
                {
                    id: "review",
                    label: t("assistant.suggestionReviewInstructions"),
                    prompt: t("assistant.suggestionReviewInstructions"),
                },
                {
                    id: "test",
                    label: t("assistant.suggestionTestAssistant"),
                    prompt: t("assistant.suggestionTestAssistant"),
                },
            ];
        default:
            return [
                {
                    id: "day",
                    label: t("assistant.suggestionDaySummary"),
                    prompt: t("assistant.suggestionDaySummary"),
                },
                {
                    id: "unanswered",
                    label: t("assistant.suggestionUnanswered"),
                    prompt: t("assistant.suggestionUnanswered"),
                },
                {
                    id: "tomorrow",
                    label: t("assistant.suggestionTomorrow"),
                    prompt: t("assistant.suggestionTomorrow"),
                },
            ];
    }
}

export type AssistantChipsProps = {
    routeId: string;
    disabled?: boolean;
    onPick: (prompt: string) => void;
};

export function AssistantChips({ routeId, disabled = false, onPick }: AssistantChipsProps) {
    const { translate: t } = useI18n();
    const suggestions = useMemo(() => suggestionsFor(routeId, t), [routeId, t]);

    return (
        <div className="poph-assistant__chips">
            {suggestions.map((suggestion) => (
                <button
                    key={suggestion.id}
                    type="button"
                    className="poph-assistant__chip"
                    disabled={disabled}
                    onClick={() => onPick(suggestion.prompt)}
                >
                    {suggestion.label}
                </button>
            ))}
        </div>
    );
}
