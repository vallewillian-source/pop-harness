import {
    IconFile,
    IconPencil,
    IconPlus,
    IconSliders,
    IconTrash,
    SofaButton,
    SofaCard,
    SofaEmptyState,
    SofaErrorState,
    SofaIconButton,
    SofaSkeleton,
    SofaTag,
} from "@sofacoding/sofa-ui";
import type { LibraryFile } from "../../../api/files";
import { useI18n } from "../../../i18n";
import { useConsoleMode } from "../../shell/mode";
import { fileExtension, readableSize } from "./format";

export type FilesTableProps = {
    files: LibraryFile[];
    loading: boolean;
    error: string | null;
    downloadingId: string | null;
    onRetry: () => void;
    onUpload: () => void;
    onDelete: (file: LibraryFile) => void;
    onDownload: (file: LibraryFile) => void;
    onDocumentFields?: (file: LibraryFile) => void;
};

function isPdf(mime: string): boolean {
    return mime.split(";")[0]?.trim().toLowerCase() === "application/pdf";
}

export function FilesTable({
    files,
    loading,
    error,
    downloadingId,
    onRetry,
    onUpload,
    onDelete,
    onDownload,
    onDocumentFields,
}: FilesTableProps) {
    const { translate: t } = useI18n();
    const { advanced } = useConsoleMode();
    const editExplanation = `${t("agentFilesTab.editFile")} — ${t("agentFilesTab.editUnavailable")}`;

    let content;
    if (loading && files.length === 0) {
        content = (
            <SofaCard padding="md" className="poph-files__card">
                <div className="poph-files__skeleton" role="status" aria-busy="true">
                    <SofaSkeleton height={42} radius="8px" />
                    <SofaSkeleton height={66} radius="10px" />
                    <SofaSkeleton height={66} radius="10px" />
                </div>
            </SofaCard>
        );
    } else if (error !== null) {
        content = (
            <SofaCard padding="md" className="poph-files__card">
                <SofaErrorState
                    title={t("agentFilesTab.loadErrorTitle")}
                    description={t("agentFilesTab.loadErrorBody")}
                    details={error}
                    retry={{ label: t("agentFilesTab.retry"), onClick: onRetry }}
                />
            </SofaCard>
        );
    } else if (files.length === 0) {
        content = (
            <SofaCard padding="md" className="poph-files__card">
                <SofaEmptyState
                    icon={<IconFile size={20} aria-hidden="true" />}
                    title={t("agentFilesTab.emptyTitle")}
                    description={t("agentFilesTab.emptyBody")}
                    action={
                        <SofaButton
                            variant="primary"
                            size="sm"
                            icon={<IconPlus size={14} aria-hidden="true" />}
                            onClick={onUpload}
                        >
                            {t("agentFilesTab.emptyAction")}
                        </SofaButton>
                    }
                />
            </SofaCard>
        );
    } else {
        content = (
            <div className="poph-files__card">
                <table className="poph-files__table" aria-label={t("agentFilesTab.tableLabel")}>
                    <colgroup>
                        <col className="poph-files__col-file" />
                        <col className="poph-files__col-shown" />
                        <col className="poph-files__col-when" />
                        <col className="poph-files__col-size" />
                        <col className="poph-files__col-actions" />
                    </colgroup>
                    <thead>
                        <tr>
                            <th scope="col">{t("agentFilesTab.columnFile")}</th>
                            <th scope="col">{t("agentFilesTab.columnShown")}</th>
                            <th scope="col">{t("agentFilesTab.columnWhen")}</th>
                            <th scope="col">{t("agentFilesTab.columnSize")}</th>
                            <th scope="col" className="poph-files__cell-actions">
                                {t("agentFilesTab.columnActions")}
                            </th>
                        </tr>
                    </thead>
                    <tbody>
                        {files.map((file) => (
                            <tr key={file.id}>
                                <td>
                                    <div className="poph-files__identity">
                                        <IconFile
                                            size={16}
                                            aria-hidden="true"
                                            className="poph-files__icon"
                                        />
                                        <div className="poph-files__file">
                                            <button
                                                type="button"
                                                className="poph-files__name"
                                                aria-label={t("agentFilesTab.downloadFile", {
                                                    name: file.name,
                                                })}
                                                title={t("agentFilesTab.downloadFile", {
                                                    name: file.name,
                                                })}
                                                disabled={downloadingId === file.id}
                                                onClick={() => onDownload(file)}
                                            >
                                                {file.name}
                                            </button>
                                            <SofaTag tier="quiet">
                                                {fileExtension(
                                                    file.name,
                                                    file.mime,
                                                    t("agentFilesTab.fileTypeFallback"),
                                                )}
                                            </SofaTag>
                                            {advanced && (
                                                <span className="poph-files__advanced">
                                                    {t("agentFilesTab.advancedMeta", {
                                                        mime: file.mime,
                                                        sha: `${file.sha256.slice(0, 12)}…`,
                                                    })}
                                                </span>
                                            )}
                                        </div>
                                    </div>
                                </td>
                                <td>
                                    <span className="poph-files__shown">{file.name}</span>
                                </td>
                                <td>
                                    <span className="poph-files__when">
                                        {file.description === ""
                                            ? t("agentFilesTab.noDescription")
                                            : file.description}
                                    </span>
                                </td>
                                <td>
                                    <span className="poph-files__size">
                                        {readableSize(file.size_bytes)}
                                    </span>
                                </td>
                                <td>
                                    <div className="poph-files__actions">
                                        {isPdf(file.mime) && onDocumentFields !== undefined ? (
                                            <SofaIconButton
                                                label={t("agentFilesTab.documentFieldsLabel", {
                                                    name: file.name,
                                                })}
                                                size={32}
                                                className="poph-files__icon-document"
                                                title={t("agentFilesTab.documentFieldsLabel", {
                                                    name: file.name,
                                                })}
                                                data-document-fields={file.id}
                                                onClick={() => onDocumentFields(file)}
                                            >
                                                <IconSliders size={15} aria-hidden="true" />
                                            </SofaIconButton>
                                        ) : null}
                                        <SofaIconButton
                                            label={editExplanation}
                                            size={32}
                                            disabled
                                            title={editExplanation}
                                        >
                                            <IconPencil size={15} aria-hidden="true" />
                                        </SofaIconButton>
                                        <SofaIconButton
                                            label={t("agentFilesTab.deleteLabel", {
                                                name: file.name,
                                            })}
                                            size={32}
                                            className="poph-files__icon-danger"
                                            onClick={() => onDelete(file)}
                                        >
                                            <IconTrash size={15} aria-hidden="true" />
                                        </SofaIconButton>
                                    </div>
                                </td>
                            </tr>
                        ))}
                    </tbody>
                </table>
                <p className="poph-files__footer">
                    {t(
                        files.length === 1
                            ? "agentFilesTab.footerOne"
                            : "agentFilesTab.footerMany",
                        { count: files.length },
                    )}
                </p>
            </div>
        );
    }

    return content;
}
