import {
    IconCopy,
    IconRefresh,
    SofaButton,
    SofaCard,
    SofaTag,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { relativeTime } from "../agents/knowledge/format";
import type { KnowledgeRow } from "./libraryData";

export type TechnicalIndexProps = {
    rows: KnowledgeRow[];
    onCopyCli: () => void;
    onReindex: () => void;
};

export function TechnicalIndex({ rows, onCopyCli, onReindex }: TechnicalIndexProps) {
    const { translate: t } = useI18n();
    const snippets = rows.reduce((total, row) => total + row.snippets, 0);
    const updatedAt = rows.reduce(
        (latest, row) => Math.max(latest, row.group.updated_at),
        0,
    );

    return (
        <SofaCard padding="none" className="poph-klib-index">
            <div className="poph-klib-index__main">
                <SofaTag tier="strong">{t("library.technicalIndex")}</SofaTag>
                <span className="poph-klib-index__summary">
                    {t("library.technicalSummary", {
                        snippets,
                        groups: rows.length,
                    })}
                </span>
                {updatedAt > 0 && (
                    <span className="poph-klib-index__updated">
                        {t("library.technicalUpdated", {
                            when: relativeTime(updatedAt, t),
                        })}
                    </span>
                )}
            </div>
            <div className="poph-klib-index__actions">
                <SofaButton
                    variant="subtle"
                    size="sm"
                    icon={<IconCopy size={13} aria-hidden="true" />}
                    onClick={onCopyCli}
                >
                    {t("library.copyCli")}
                </SofaButton>
                <SofaButton
                    variant="secondary"
                    size="sm"
                    icon={<IconRefresh size={13} aria-hidden="true" />}
                    onClick={onReindex}
                >
                    {t("library.reindexAll")}
                </SofaButton>
            </div>
        </SofaCard>
    );
}
