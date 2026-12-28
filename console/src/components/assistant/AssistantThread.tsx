import { useEffect, useRef, useState } from "react";
import { IconArrowRight } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { Mascot, type MascotProps } from "../../mascot";
import { AssistantMessage, type AssistantChatMessage } from "./AssistantMessage";

export type AssistantThreadProps = {
    messages: AssistantChatMessage[];
    activityOpenId: string | null;
    onToggleActivity: (id: string) => void;
    mascot?: MascotProps;
};

export function AssistantThread({
    messages,
    activityOpenId,
    onToggleActivity,
    mascot,
}: AssistantThreadProps) {
    const { translate: t } = useI18n();
    const area = useRef<HTMLDivElement | null>(null);
    const atBottom = useRef(true);
    const [showMarker, setShowMarker] = useState(false);

    const scrollToBottom = () => {
        const element = area.current;
        if (!element) return;
        element.scrollTop = element.scrollHeight;
        atBottom.current = true;
        setShowMarker(false);
    };

    useEffect(() => {
        const element = area.current;
        if (!element) return;
        if (atBottom.current) {
            element.scrollTop = element.scrollHeight;
            setShowMarker(false);
        } else if (messages.length > 0) {
            setShowMarker(true);
        }
    }, [messages]);

    const onScroll = () => {
        const element = area.current;
        if (!element) return;
        const distance = element.scrollHeight - element.scrollTop - element.clientHeight;
        atBottom.current = distance < 48;
        if (atBottom.current) setShowMarker(false);
    };

    return (
        <div className="poph-assistant__thread-wrap">
            <div
                className="poph-assistant__thread"
                ref={area}
                onScroll={onScroll}
                role="log"
                aria-live="polite"
                aria-label={t("assistant.headerTitle")}
            >
                {messages.length === 0 ? (
                    <div className="poph-assistant__empty">
                        <Mascot
                            {...mascot}
                            size={76}
                            greet
                            playful
                            area=".poph-assistant"
                            className="poph-assistant__empty-mascot"
                        />
                        <p className="poph-assistant__empty-title">{t("assistant.emptyTitle")}</p>
                        <p className="poph-assistant__empty-text">{t("assistant.emptyDescription")}</p>
                    </div>
                ) : (
                    <>
                        <p className="poph-assistant__day">{t("assistant.today")}</p>
                        {messages.map((message) => (
                            <AssistantMessage
                                key={message.id}
                                message={message}
                                activityOpen={activityOpenId === message.id}
                                onToggleActivity={() => onToggleActivity(message.id)}
                            />
                        ))}
                    </>
                )}
            </div>
            {showMarker && (
                <button type="button" className="poph-assistant__new-marker" onClick={scrollToBottom}>
                    <IconArrowRight size={13} aria-hidden="true" />
                    {t("assistant.newMessages")}
                </button>
            )}
        </div>
    );
}
