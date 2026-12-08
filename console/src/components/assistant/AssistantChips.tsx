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
                    id: "summarize",
                    label: t("assistant.suggestionSummarize"),
                    prompt: t("assistant.suggestionSummarizePrompt"),
                },
                {
                    id: "reply",
                    label: t("assistant.suggestionSuggestReply"),
                    prompt: t("assistant.suggestionSuggestReplyPrompt"),
                },
                {
                    id: "next",
                    label: t("assistant.suggestionNextSteps"),
                    prompt: t("assistant.suggestionNextStepsPrompt"),
                },
            ];
        case "agents.instructions":
        case "agents.list":
            return [
                {
                    id: "review",
                    label: t("assistant.suggestionReviewInstructions"),
                    prompt: t("assistant.suggestionReviewInstructionsPrompt"),
                },
                {
                    id: "test",
                    label: t("assistant.suggestionTestAssistant"),
                    prompt: t("assistant.suggestionTestAssistantPrompt"),
                },
            ];
        default:
            return [
                {
                    id: "queue",
                    label: t("assistant.suggestionQueue"),
                    prompt: t("assistant.suggestionQueuePrompt"),
                },
                {
                    id: "find",
                    label: t("assistant.suggestionFind"),
                    prompt: t("assistant.suggestionFindPrompt"),
                },
                {
                    id: "assistants",
                    label: t("assistant.suggestionActiveAssistants"),
                    prompt: t("assistant.suggestionActiveAssistantsPrompt"),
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
    const { translate: t, locale } = useI18n();
    const suggestions = useMemo(() => suggestionsFor(routeId, t), [routeId, t, locale]);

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
