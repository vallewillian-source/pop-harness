import { useI18n } from "../../i18n";
import type { AssistantThread } from "../../api/assistant";

export type AssistantHistoryProps = {
    threads: AssistantThread[];
    activeId: string | null;
    loading: boolean;
    onSelect: (thread: AssistantThread) => void;
};

export function AssistantHistory({
    threads,
    activeId,
    loading,
    onSelect,
}: AssistantHistoryProps) {
    const { translate: t, formatDate, formatTime } = useI18n();

    return (
        <div className="poph-assistant__history" aria-label={t("assistant.historyTitle")}>
            <p className="poph-assistant__history-title">{t("assistant.historyTitle")}</p>
            {loading && threads.length === 0 && (
                <p className="poph-assistant__history-empty">{t("assistant.historyEmpty")}</p>
            )}
            {!loading && threads.length === 0 && (
                <p className="poph-assistant__history-empty">{t("assistant.historyEmpty")}</p>
            )}
            <ul className="poph-assistant__history-list">
                {threads.map((thread) => {
                    const active = thread.id === activeId;
                    const updated = thread.updated_at;
                    const when =
                        updated === undefined || updated === null
                            ? ""
                            : `${formatDate(updated)} · ${formatTime(updated)}`;
                    return (
                        <li key={thread.id}>
                            <button
                                type="button"
                                className={
                                    active
                                        ? "poph-assistant__history-item poph-assistant__history-item--active"
                                        : "poph-assistant__history-item"
                                }
                                aria-current={active ? "true" : undefined}
                                onClick={() => onSelect(thread)}
                            >
                                <span className="poph-assistant__history-name">
                                    {thread.title.trim() === ""
                                        ? t("assistant.threadUntitled")
                                        : thread.title}
                                </span>
                                {when !== "" && (
                                    <span className="poph-assistant__history-when">
                                        {t("assistant.historyUpdated", { date: when })}
                                    </span>
                                )}
                            </button>
                        </li>
                    );
                })}
            </ul>
        </div>
    );
}
