import {
    IconClock,
    IconClose,
    IconPlus,
    SofaIconButton,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { Mascot, type MascotProps } from "../../mascot";
import { IconChat, IconChevronsUpDown } from "../shell/icons";

export type AssistantHeaderProps = {
    historyOpen: boolean;
    onToggleHistory: () => void;
    onNew: () => void;
    onClose?: () => void;
    mascot?: MascotProps;
};

export function AssistantHeader({
    historyOpen,
    onToggleHistory,
    onNew,
    onClose,
    mascot,
}: AssistantHeaderProps) {
    const { translate: t } = useI18n();

    return (
        <header className="poph-assistant__header">
            <Mascot
                {...mascot}
                {...(mascot?.active === false ? { label: undefined } : {})}
                size={40}
                playful
                area=".poph-assistant"
                className="poph-assistant__mascot"
            />
            <button
                type="button"
                className="poph-assistant__selector"
                aria-expanded={historyOpen}
                aria-label={t("assistant.historyTitle")}
                onClick={onToggleHistory}
            >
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
