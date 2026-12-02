import { useId, useState } from "react";
import {
    IconDownload,
    IconUpload,
    SofaBanner,
    SofaButton,
    SofaCheckbox,
    SofaConfirmDialog,
    SofaField,
    SofaSpinner,
} from "@sofacoding/sofa-ui";
import {
    LIMIT_IMPORT_BYTES,
    SHOWN_EXAMPLES,
    backupFailure,
    downloadFile,
    exceedsLimit,
    exportOrg,
    importOrg,
    overwriteRefusal,
    readFileText,
    sampleText,
    sizeInMb,
    tableName,
    type BackupFailure,
    type ImportReport,
    type OverwriteRefusal,
} from "../../api/backup";
import type { Org } from "../../api/client";
import { useI18n } from "../../i18n";
import { formatNumber } from "../../i18n/format";

type SelectedFile = {
    file: File;
    refused: boolean;
};

function FailureNotice({
    failure,
    onRetry,
}: {
    failure: BackupFailure;
    onRetry?: () => void;
}) {
    const { translate: t } = useI18n();
    return (
        <SofaBanner tone="danger" title={failure.title}>
            <p className="poph-co-backup__line">{failure.texto}</p>
            {failure.conflicts !== undefined && (
                <ul className="poph-co-backup__list">
                    {failure.conflicts.items.map((item) => (
                        <li key={item}>{item}</li>
                    ))}
                    {failure.conflicts.more > 0 && (
                        <li>+{failure.conflicts.more}</li>
                    )}
                </ul>
            )}
            {failure.versions !== undefined && (
                <p className="poph-co-backup__line">
                    {t("orgs.failureVersionLine", {
                        file: failure.versions.file,
                        instance: failure.versions.installation,
                    })}
                </p>
            )}
            {failure.canRetry && onRetry !== undefined && (
                <div className="poph-co-backup__actions">
                    <SofaButton variant="secondary" size="sm" onClick={onRetry}>
                        {t("company.retry")}
                    </SofaButton>
                </div>
            )}
        </SofaBanner>
    );
}

function RefusalCard({
    refusal,
    busy,
    onAuthorize,
    onCancel,
}: {
    refusal: OverwriteRefusal;
    busy: boolean;
    onAuthorize: () => void;
    onCancel: () => void;
}) {
    const { translate: t, formatNumber: fmt } = useI18n();
    const [allowed, setAllowed] = useState(false);
    return (
        <div className="poph-co-backup__refusal">
            <p className="poph-co-backup__line">
                {t("orgs.backupOverwriteTitle")} — {t("orgs.backupOverwriteText")}
            </p>
            <p className="poph-co-backup__line">
                {t(
                    refusal.lines === 1
                        ? "orgs.backupOverwriteLinesOne"
                        : "orgs.backupOverwriteLinesMany",
                    { count: refusal.lines },
                )}
            </p>
            <table className="poph-co-backup__table">
                <thead>
                    <tr>
                        <th>{t("orgs.backupTableColumn")}</th>
                        <th>{t("orgs.backupRowsColumn")}</th>
                    </tr>
                </thead>
                <tbody>
                    {Object.entries(refusal.tabelas).map(([table, count]) => (
                        <tr key={table}>
                            <td>{tableName(table)}</td>
                            <td>{fmt(count)}</td>
                        </tr>
                    ))}
                </tbody>
            </table>
            {refusal.examples.length > 0 && (
                <>
                    <p className="poph-co-backup__line">
                        {t("orgs.backupExamplesHeading")}
                    </p>
                    <ul className="poph-co-backup__list">
                        {refusal.examples.slice(0, SHOWN_EXAMPLES).map((item) => (
                            <li key={item}>{sampleText(item)}</li>
                        ))}
                    </ul>
                </>
            )}
            <SofaCheckbox
                label={t("orgs.backupOverwriteConfirm")}
                checked={allowed}
                onChange={(event) => setAllowed(event.target.checked)}
            />
            <div className="poph-co-backup__actions">
                <SofaButton
                    variant="primary"
                    disabled={!allowed || busy}
                    loading={busy}
                    onClick={onAuthorize}
                >
                    {t("orgs.backupOverwriteConfirm")}
                </SofaButton>
                <SofaButton variant="secondary" disabled={busy} onClick={onCancel}>
                    {t("common.cancel")}
                </SofaButton>
            </div>
        </div>
    );
}

function ImportResult({ report }: { report: ImportReport }) {
    const { translate: t } = useI18n();
    const rows = Object.entries(report.tables);
    return (
        <div className="poph-co-backup__result" role="status">
            <SofaBanner
                tone="success"
                title={
                    report.org.created
                        ? t("orgs.backupReportCreated")
                        : t("orgs.backupReportWritten")
                }
            >
                <p className="poph-co-backup__line">
                    {t("orgs.backupReportTotals", {
                        total: report.total,
                        inserted: rows.reduce((sum, [, value]) => sum + value.inserted, 0),
                        updated: rows.reduce((sum, [, value]) => sum + value.updated, 0),
                    })}
                </p>
            </SofaBanner>
            {report.total > 0 && (
                <table className="poph-co-backup__table">
                    <thead>
                        <tr>
                            <th>{t("orgs.backupTableColumn")}</th>
                            <th>{t("orgs.backupNewColumn")}</th>
                            <th>{t("orgs.backupUpdatedColumn")}</th>
                        </tr>
                    </thead>
                    <tbody>
                        {rows.map(([table, value]) => (
                            <tr key={table}>
                                <td>{tableName(table)}</td>
                                <td>{formatNumber(value.inserted)}</td>
                                <td>{formatNumber(value.updated)}</td>
                            </tr>
                        ))}
                    </tbody>
                </table>
            )}
            {report.secretsToRedo > 0 && (
                <SofaBanner
                    tone="warn"
                    title={t("orgs.backupSecretsTitle")}
                >
                    <p className="poph-co-backup__line">
                        {t(
                            report.secretsToRedo === 1
                                ? "orgs.backupSecretsOne"
                                : "orgs.backupSecretsMany",
                            { count: report.secretsToRedo },
                        )}
                    </p>
                    <p className="poph-co-backup__line">
                        {t("orgs.backupSecretsAction")}
                    </p>
                </SofaBanner>
            )}
            {report.index.knowledgeBase.passages > 0 ? (
                <SofaBanner tone="info" title={t("orgs.backupIndexReadyTitle")}>
                    {t("orgs.backupIndexReady", {
                        chunks: report.index.knowledgeBase.passages,
                        agents: report.index.knowledgeBase.agents,
                        productChunks: report.index.products.passages,
                    })}
                </SofaBanner>
            ) : (
                report.index.knowledgeBase.agents > 0 && (
                    <SofaBanner
                        tone="warn"
                        title={t("orgs.backupIndexPendingTitle")}
                    >
                        {t("orgs.backupIndexPending")}
                    </SofaBanner>
                )
            )}
        </div>
    );
}

export function CompanyBackupTab({ org }: { org: Org }) {
    const { translate: t } = useI18n();
    const fileId = useId();
    const [withConversations, setConversations] = useState(false);
    const [exporting, setExporting] = useState(false);
    const [exportNotice, setExportNotice] = useState<string | null>(null);
    const [exportFailure, setExportFailure] = useState<BackupFailure | null>(null);

    const [selected, setSelected] = useState<SelectedFile | null>(null);
    const [confirming, setConfirming] = useState(false);
    const [importing, setImporting] = useState(false);
    const [importFailure, setImportFailure] = useState<BackupFailure | null>(null);
    const [refusal, setRefusal] = useState<OverwriteRefusal | null>(null);
    const [report, setReport] = useState<ImportReport | null>(null);

    async function runExport() {
        setExporting(true);
        setExportNotice(null);
        setExportFailure(null);
        try {
            const exported = await exportOrg(org.id, withConversations);
            downloadFile(exported);
            setExportNotice(t("orgs.backupDownloaded", { name: exported.nome }));
        } catch (failure) {
            setExportFailure(backupFailure(failure, "export"));
        } finally {
            setExporting(false);
        }
    }

    function chooseFile(file: File | null) {
        setReport(null);
        setImportFailure(null);
        setRefusal(null);
        if (file === null) {
            setSelected(null);
            return;
        }
        setSelected({ file, refused: exceedsLimit(file.size) });
    }

    async function runImport(overwrite: boolean) {
        if (selected === null || selected.refused) return;
        setImporting(true);
        setReport(null);
        setImportFailure(null);
        setRefusal(null);
        try {
            const text = await readFileText(selected.file);
            const result = await importOrg(org.id, text, overwrite);
            setReport(result);
            setSelected(null);
            setConfirming(false);
        } catch (failure) {
            const refusalServer = overwriteRefusal(failure);
            if (refusalServer !== null) {
                setRefusal(refusalServer);
            } else {
                setImportFailure(backupFailure(failure, "import"));
            }
        } finally {
            setImporting(false);
        }
    }

    return (
        <div className="poph-co-stack">
            <section className="poph-co-panel" aria-labelledby="poph-co-exportar">
                <div className="poph-co-panel__head">
                    <div>
                        <h2 id="poph-co-exportar" className="poph-co-panel__title">
                            {t("orgs.backupExportHeading")}
                        </h2>
                        <p className="poph-co-muted poph-co-panel__subtitle">
                            {t("company.exportHelp")}
                        </p>
                    </div>
                </div>
                <div className="poph-co-backup__block">
                    <SofaCheckbox
                        label={t("orgs.backupIncludeConversations")}
                        description={t("orgs.backupIncludeConversationsDescription")}
                        checked={withConversations}
                        disabled={exporting}
                        onChange={(event) => setConversations(event.target.checked)}
                    />
                    <div className="poph-co-backup__actions">
                        <SofaButton
                            variant="secondary"
                            icon={<IconDownload size={14} aria-hidden="true" />}
                            loading={exporting}
                            disabled={exporting}
                            onClick={() => void runExport()}
                        >
                            {t("orgs.backupDownload")}
                        </SofaButton>
                    </div>
                    {exporting && (
                        <p className="poph-co-muted" role="status">
                            {t("orgs.backupGenerating")}
                        </p>
                    )}
                    {exportNotice !== null && !exporting && (
                        <SofaBanner tone="success">{exportNotice}</SofaBanner>
                    )}
                    {exportFailure !== null && (
                        <FailureNotice
                            failure={exportFailure}
                            onRetry={exportFailure.canRetry ? () => void runExport() : undefined}
                        />
                    )}
                </div>
            </section>

            <section className="poph-co-panel" aria-labelledby="poph-co-importar">
                <div className="poph-co-panel__head">
                    <div>
                        <h2 id="poph-co-importar" className="poph-co-panel__title">
                            {t("orgs.backupImportHeading")}
                        </h2>
                        <p className="poph-co-muted poph-co-panel__subtitle">
                            {t("company.importHelp")}
                        </p>
                    </div>
                </div>
                <div className="poph-co-backup__block">
                    <SofaField
                        label={t("orgs.backupFileLabel")}
                        hint={t("orgs.backupFileHint", {
                            limit: sizeInMb(LIMIT_IMPORT_BYTES),
                        })}
                        error={
                            selected?.refused === true
                                ? t("orgs.backupFileTooLarge", {
                                      size: sizeInMb(selected.file.size),
                                      limit: sizeInMb(LIMIT_IMPORT_BYTES),
                                  })
                                : undefined
                        }
                        htmlFor={fileId}
                    >
                        {(control) => (
                            <input
                                id={control.id}
                                className="poph-co-backup__file"
                                type="file"
                                accept=".json,application/json"
                                disabled={importing}
                                aria-describedby={control.describedBy}
                                aria-invalid={control.invalid}
                                onChange={(event) =>
                                    chooseFile(event.target.files?.[0] ?? null)
                                }
                            />
                        )}
                    </SofaField>
                    {selected !== null && !selected.refused && (
                        <p className="poph-co-muted">
                            {t("orgs.backupFileChosen", {
                                name: selected.file.name,
                                size: sizeInMb(selected.file.size),
                            })}
                        </p>
                    )}
                    <div className="poph-co-backup__actions">
                        <SofaButton
                            variant="primary"
                            icon={<IconUpload size={14} aria-hidden="true" />}
                            disabled={selected === null || selected.refused || importing}
                            onClick={() => setConfirming(true)}
                        >
                            {t("orgs.backupImportButton")}
                        </SofaButton>
                    </div>
                    {importing && (
                        <div className="poph-co-backup__progress">
                            <SofaSpinner size={16} label={t("orgs.backupImporting")} />
                        </div>
                    )}
                    {importFailure !== null && (
                        <FailureNotice
                            failure={importFailure}
                            onRetry={
                                importFailure.canRetry && selected !== null
                                    ? () => setConfirming(true)
                                    : undefined
                            }
                        />
                    )}
                    {refusal !== null && (
                        <RefusalCard
                            refusal={refusal}
                            busy={importing}
                            onAuthorize={() => void runImport(true)}
                            onCancel={() => setRefusal(null)}
                        />
                    )}
                    {report !== null && <ImportResult report={report} />}
                </div>
            </section>

            <SofaConfirmDialog
                open={confirming}
                onOpenChange={(open) => {
                    if (!open && !importing) setConfirming(false);
                }}
                title={t("orgs.backupConfirmTitle")}
                description={
                    selected === null
                        ? t("orgs.backupConfirmNoFile")
                        : t("orgs.backupConfirmDescription", {
                              name: selected.file.name,
                              size: sizeInMb(selected.file.size),
                          })
                }
                confirmLabel={t("orgs.backupConfirmAction")}
                cancelLabel={t("common.cancel")}
                closeLabel={t("orgs.backupConfirmClose")}
                onConfirm={() => void runImport(false)}
                loading={importing}
            />
        </div>
    );
}
