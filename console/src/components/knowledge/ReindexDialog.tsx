import {
    SofaBanner,
    SofaButton,
    SofaModal,
    SofaProgress,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";

export type ReindexSummary = {
    groups: number;
    snippets: number;
    agents: number;
};

export type ReindexReport = {
    added: number;
    changed: number;
    unchanged: number;
    removed: number;
};

export type ReindexDialogProps = {
    open: boolean;
    all: boolean;
    summary: ReindexSummary;
    busy: boolean;
    progress: { done: number; total: number } | null;
    error: string | null;
    report: ReindexReport | null;
    onClose: () => void;
    onConfirm: () => void;
};

export function ReindexDialog({
    open,
    all,
    summary,
    busy,
    progress,
    error,
    report,
    onClose,
    onConfirm,
}: ReindexDialogProps) {
    const { translate: t } = useI18n();

    return (
        <SofaModal
            open={open}
            onOpenChange={(next) => {
                if (!next && !busy) onClose();
            }}
            title={all ? t("library.reindexTitle") : t("library.reindexGroupTitle")}
            description={all ? t("library.reindexBody") : t("library.reindexGroupBody")}
            closeLabel={t("library.reindexClose")}
            size="sm"
            id="poph-klib-reindexar"
            footer={
                report !== null ? (
                    <SofaButton variant="primary" onClick={onClose}>
                        {t("library.siteClose")}
                    </SofaButton>
                ) : (
                    <>
                        <SofaButton variant="secondary" disabled={busy} onClick={onClose}>
                            {t("library.reindexCancel")}
                        </SofaButton>
                        <SofaButton
                            variant="primary"
                            loading={busy}
                            disabled={busy || summary.agents === 0}
                            onClick={onConfirm}
                        >
                            {all
                                ? t("library.reindexConfirm")
                                : t("library.reindexGroupConfirm")}
                        </SofaButton>
                    </>
                )
            }
        >
            <div className="poph-klib-reindex">
                <dl className="poph-klib-reindex__rows">
                    <div className="poph-klib-reindex__row">
                        <dt>
                            {all
                                ? t("library.reindexGroups")
                                : t("library.reindexGroupLabel")}
                        </dt>
                        <dd>
                            {summary.groups === 1
                                ? t("library.reindexGroupsValueOne", {
                                      snippets: summary.snippets,
                                  })
                                : t("library.reindexGroupsValue", {
                                      groups: summary.groups,
                                      snippets: summary.snippets,
                                  })}
                        </dd>
                    </div>
                    <div className="poph-klib-reindex__row">
                        <dt>{t("library.reindexAgents")}</dt>
                        <dd>
                            {summary.agents === 1
                                ? t("library.reindexAgentsValueOne")
                                : t("library.reindexAgentsValue", {
                                      count: summary.agents,
                                  })}
                        </dd>
                    </div>
                    <div className="poph-klib-reindex__row">
                        <dt>{t("library.reindexModel")}</dt>
                        <dd>{t("library.reindexModelValue")}</dd>
                    </div>
                    <div className="poph-klib-reindex__row">
                        <dt>{t("library.reindexLast")}</dt>
                        <dd>{t("library.reindexLastValue")}</dd>
                    </div>
                </dl>

                {busy && progress !== null && (
                    <div className="poph-klib-reindex__progress">
                        <p className="poph-klib-reindex__progress-text">
                            {t("library.reindexRunning", {
                                done: progress.done,
                                total: progress.total,
                            })}
                        </p>
                        <SofaProgress
                            value={progress.done}
                            max={Math.max(progress.total, 1)}
                            height={6}
                            label={t("library.reindexAgents")}
                        />
                    </div>
                )}

                {summary.agents === 0 && (
                    <SofaBanner tone="warn" title={t("library.reindexNoAgents")} />
                )}

                {error !== null && (
                    <SofaBanner tone="danger" title={t("library.reindexFailed")}>
                        {error}
                    </SofaBanner>
                )}

                {report !== null && (
                    <SofaBanner tone="success" title={t("library.reindexDone")}>
                        {t("library.reindexReport", {
                            added: report.added,
                            changed: report.changed,
                            unchanged: report.unchanged,
                            removed: report.removed,
                        })}
                    </SofaBanner>
                )}

                <SofaBanner tone="info" title={t("library.reindexInfo")} />
            </div>
        </SofaModal>
    );
}
