import {
    IconClock,
    IconClose,
    IconPlus,
    SofaIcon,
    SofaIconButton,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { IconChat, IconChevronsUpDown } from "../shell/icons";

export type AssistantHeaderProps = {
    historyOpen: boolean;
    onToggleHistory: () => void;
    onNew: () => void;
    onClose?: () => void;
};

export function AssistantHeader({
    historyOpen,
    onToggleHistory,
    onNew,
    onClose,
}: AssistantHeaderProps) {
    const { translate: t } = useI18n();

    return (
        <header className="poph-assistant__header">
            <button
                type="button"
                className="poph-assistant__selector"
                aria-expanded={historyOpen}
                aria-label={t("assistant.historyTitle")}
                onClick={onToggleHistory}
            >
                <span className="poph-assistant__avatar" aria-hidden="true">
                    <SofaIcon size={18}>
                        <path d="M12 8V4H8" />
                        <rect width="16" height="12" x="4" y="8" rx="2" />
                        <path d="M2 14h2" />
                        <path d="M20 14h2" />
                        <path d="M15 13v2" />
                        <path d="M9 13v2" />
                    </SofaIcon>
                </span>
                <span className="poph-assistant__identity">
                    <span className="poph-assistant__name">{t("assistant.headerTitle")}</span>
                    <span className="poph-assistant__subtitle">
                        <i className="poph-assistant__status-dot" aria-hidden="true" />
                        {t("assistant.headerSubtitle")}
                    </span>
                </span>
                <IconChevronsUpDown size={14} aria-hidden="true" className="poph-assistant__chevron" />
            </button>
            <div className="poph-assistant__header-actions">
                <SofaIconButton
                    size={28}
                    label={historyOpen ? t("assistant.returnToChat") : t("assistant.history")}
                    className="poph-assistant__icon-button"
                    onClick={onToggleHistory}
                >
                    {historyOpen ? (
                        <IconChat size={16} aria-hidden="true" />
                    ) : (
                        <IconClock size={16} aria-hidden="true" />
                    )}
                </SofaIconButton>
                <SofaIconButton
                    size={28}
                    label={t("assistant.newConversation")}
                    className="poph-assistant__icon-button"
                    onClick={onNew}
                >
                    <IconPlus size={16} aria-hidden="true" />
                </SofaIconButton>
                {onClose !== undefined && (
                    <SofaIconButton
                        size={28}
                        label={t("assistant.close")}
                        className="poph-assistant__icon-button"
                        onClick={onClose}
                    >
                        <IconClose size={16} aria-hidden="true" />
                    </SofaIconButton>
                )}
            </div>
        </header>
    );
}
