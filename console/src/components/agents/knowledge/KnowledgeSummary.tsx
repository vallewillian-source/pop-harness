import {
    IconFolder,
    IconLink,
    IconMessage,
    IconPlus,
    IconRefresh,
    IconUpload,
    SofaButton,
    SofaCard,
    SofaMenu,
    SofaStatusIndicator,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";
import { useConsoleMode } from "../../shell/mode";

export type KnowledgeStatus = "empty" | "ready" | "stale";

export type KnowledgeSummaryProps = {
    groupCount: number;
    snippetCount: number;
    snippetsKnown: boolean;
    status: KnowledgeStatus;
    reindexing: boolean;
    onReindex: () => void;
    onLink: () => void;
    onUpload: () => void;
    onSite: () => void;
    onQuestion: () => void;
    onGroup: () => void;
};

const STATUS_TONE = {
    empty: "muted",
    ready: "success",
    stale: "attention",
} as const;

const STATUS_KEY = {
    empty: "agentKnowledgeTab.searchEmpty",
    ready: "agentKnowledgeTab.searchReady",
    stale: "agentKnowledgeTab.searchStale",
} as const;

export function KnowledgeSummary({
    groupCount,
    snippetCount,
    snippetsKnown,
    status,
    reindexing,
    onReindex,
    onLink,
    onUpload,
    onSite,
    onQuestion,
    onGroup,
}: KnowledgeSummaryProps) {
    const { translate: t } = useI18n();
    const { advanced } = useConsoleMode();

    const groups = t(
        groupCount === 1
            ? "agentKnowledgeTab.groupsLinkedOne"
            : "agentKnowledgeTab.groupsLinkedMany",
        { count: groupCount },
    );
    const snippets = snippetsKnown
        ? t(
              snippetCount === 1
                  ? "agentKnowledgeTab.snippetsOne"
                  : "agentKnowledgeTab.snippetsMany",
              { count: snippetCount },
          )
        : "…";

    return (
        <SofaCard padding="none" className="poph-knw__summary">
            <div className="poph-knw__summary-counts">
                <span className="poph-knw__totals">
                    {t("agentKnowledgeTab.summaryLine", { groups, snippets })}
                </span>
                <span className="poph-knw__divider" aria-hidden="true" />
                <SofaStatusIndicator tone={STATUS_TONE[status]}>
                    {t(STATUS_KEY[status])}
                </SofaStatusIndicator>
                {advanced && (
                    <SofaButton
                        variant="subtle"
                        size="sm"
                        icon={<IconRefresh size={14} aria-hidden="true" />}
                        loading={reindexing}
                        onClick={onReindex}
                    >
                        {t("agentKnowledgeTab.reindex")}
                    </SofaButton>
                )}
            </div>
            <div className="poph-knw__summary-actions">
                <SofaButton variant="secondary" size="sm" onClick={onLink}>
                    {t("agentKnowledgeTab.linkGroup")}
                </SofaButton>
                <SofaMenu
                    align="end"
                    label={t("agentKnowledgeTab.addMenuLabel")}
                    items={[
                        {
                            id: "upload",
                            label: t("agentKnowledgeTab.addUpload"),
                            icon: <IconUpload size={14} aria-hidden="true" />,
                            onSelect: onUpload,
                        },
                        {
                            id: "site",
                            label: t("agentKnowledgeTab.addSite"),
                            icon: <IconLink size={14} aria-hidden="true" />,
                            onSelect: onSite,
                        },
                        {
                            id: "question",
                            label: t("agentKnowledgeTab.addQa"),
                            icon: <IconMessage size={14} aria-hidden="true" />,
                            onSelect: onQuestion,
                        },
                        {
                            id: "group",
                            label: t("agentKnowledgeTab.addEmptyGroup"),
                            icon: <IconFolder size={14} aria-hidden="true" />,
                            onSelect: onGroup,
                        },
                    ]}
                    trigger={
                        <SofaButton
                            variant="primary"
                            size="sm"
                            icon={<IconPlus size={14} aria-hidden="true" />}
                        >
                            {t("agentKnowledgeTab.addKnowledge")}
                        </SofaButton>
                    }
                />
            </div>
        </SofaCard>
    );
}
