import { useEffect, useRef, useState } from "react";
import {
    IconUpload,
    SofaBanner,
    SofaButton,
    SofaConfirmDialog,
    SofaModal,
} from "@sofacoding/sofa-ui";
import { ApiError, requestBytes } from "../../api/client";
import {
    deleteDocument,
    documentInUseFlows,
    type DocumentUsage,
} from "../../api/documentFields";
import { listFiles, type LibraryFile } from "../../api/files";
import { useI18n } from "../../i18n";
import { useSession } from "../../session/Session";
import { useAgentWorkspace } from "../../components/agents/agentData";
import { FilesTable } from "../../components/agents/files/FilesTable";
import { UploadFileDialog } from "../../components/agents/files/UploadFileDialog";
import { DocumentFieldsModal } from "../../components/documents/DocumentFieldsModal";
import "../../styles/agent-files.css";

type Notice = { tone: "success" | "danger"; title: string; body?: string };

type BlockedDelete = {
    file: LibraryFile;
    flows: DocumentUsage[];
};

export function AgentFilesTab() {
    const { orgId, agentId, files, replaceFiles } = useAgentWorkspace();
    const { canWrite } = useSession();
    const { translate: t } = useI18n();

    const [loading, setLoading] = useState(false);
    const [error, setError] = useState<string | null>(null);
    const [uploadOpen, setUploadOpen] = useState(false);
    const [deleteTarget, setDeleteTarget] = useState<LibraryFile | null>(null);
    const [deleteBlocked, setDeleteBlocked] = useState<BlockedDelete | null>(null);
    const [deleting, setDeleting] = useState(false);
    const [downloadingId, setDownloadingId] = useState<string | null>(null);
    const [documentFile, setDocumentFile] = useState<LibraryFile | null>(null);
    const [notice, setNotice] = useState<Notice | null>(null);
    const documentTriggerRef = useRef<HTMLElement | null>(null);
    const pendingFocusIdRef = useRef<string | null>(null);

    useEffect(() => {
        if (documentFile !== null) return;
        const pendingId = pendingFocusIdRef.current;
        pendingFocusIdRef.current = null;
        let target: HTMLElement | null = null;
        if (pendingId !== null) {
            target =
                Array.from(document.querySelectorAll<HTMLElement>("[data-document-fields]")).find(
                    (element) => element.dataset.documentFields === pendingId,
                ) ?? null;
        }
        if (target === null) target = documentTriggerRef.current;
        documentTriggerRef.current = null;
        if (target !== null && target.isConnected) target.focus();
    }, [documentFile]);

    const describe = (failure: unknown): string => {
        if (failure instanceof ApiError) {
            return t("agentFilesTab.apiError", {
                message: failure.message,
                code: failure.code,
            });
        }
        if (failure instanceof Error) return failure.message;
        return String(failure);
    };

    const reload = async () => {
        setLoading(true);
        setError(null);
        try {
            replaceFiles(await listFiles(orgId, agentId));
        } catch (failure) {
            setError(describe(failure));
        } finally {
            setLoading(false);
        }
    };

    const download = async (file: LibraryFile) => {
        setDownloadingId(file.id);
        setNotice(null);
        try {
            const path = `/admin/v1/orgs/${encodeURIComponent(orgId)}/agents/${encodeURIComponent(
                agentId,
            )}/files/${encodeURIComponent(file.id)}/content`;
            const { blob } = await requestBytes(path);
            const url = URL.createObjectURL(blob);
            const link = document.createElement("a");
            link.href = url;
            link.download = file.name;
            document.body.appendChild(link);
            link.click();
            link.remove();
            URL.revokeObjectURL(url);
        } catch (failure) {
            setNotice({
                tone: "danger",
                title: t("agentFilesTab.downloadFailed", { message: describe(failure) }),
            });
        } finally {
            setDownloadingId(null);
        }
    };

    const openDocumentFields = (file: LibraryFile) => {
        documentTriggerRef.current =
            document.activeElement instanceof HTMLElement ? document.activeElement : null;
        pendingFocusIdRef.current = file.id;
        setDocumentFile(file);
    };

    const remove = async () => {
        const target = deleteTarget;
        if (target === null) return;
        setDeleting(true);
        setNotice(null);
        try {
            await deleteDocument(orgId, agentId, target.id);
            replaceFiles(files.filter((file) => file.id !== target.id));
            setDeleteTarget(null);
            setNotice({ tone: "success", title: t("agentFilesTab.deletedNotice") });
        } catch (failure) {
            const flows = documentInUseFlows(failure);
            setDeleteTarget(null);
            if (flows !== null) {
                setDeleteBlocked({ file: target, flows });
                return;
            }
            setNotice({
                tone: "danger",
                title: t("agentFilesTab.deleteFailed", { message: describe(failure) }),
            });
        } finally {
            setDeleting(false);
        }
    };

    return (
        <div className="poph-files">
            <div className="poph-files__top">
                <SofaBanner
                    tone="info"
                    title={t("agentFilesTab.bannerTitle")}
                    className="poph-files__banner"
                >
                    {t("agentFilesTab.bannerBody")}
                </SofaBanner>
                <SofaButton
                    variant="primary"
                    icon={<IconUpload size={14} aria-hidden="true" />}
                    onClick={() => setUploadOpen(true)}
                >
                    {t("agentFilesTab.upload")}
                </SofaButton>
            </div>

            {notice !== null && (
                <SofaBanner
                    tone={notice.tone}
                    title={notice.title}
                    dismissLabel={t("agentFilesTab.noticeClose")}
                    onDismiss={() => setNotice(null)}
                >
                    {notice.body}
                </SofaBanner>
            )}

            <FilesTable
                files={files}
                loading={loading}
                error={error}
                downloadingId={downloadingId}
                onRetry={() => void reload()}
                onUpload={() => setUploadOpen(true)}
                onDelete={setDeleteTarget}
                onDownload={(file) => void download(file)}
                onDocumentFields={openDocumentFields}
            />

            <UploadFileDialog
                orgId={orgId}
                agentId={agentId}
                open={uploadOpen}
                onClose={() => setUploadOpen(false)}
                onUploaded={(file) => {
                    replaceFiles([file, ...files.filter((item) => item.id !== file.id)]);
                    setNotice({ tone: "success", title: t("agentFilesTab.uploadedNotice") });
                }}
            />

            <SofaConfirmDialog
                open={deleteTarget !== null}
                onOpenChange={(next) => {
                    if (!next && !deleting) setDeleteTarget(null);
                }}
                title={t("agentFilesTab.deleteTitle")}
                description={t("agentFilesTab.deleteBody", {
                    name: deleteTarget?.name ?? "",
                })}
                confirmLabel={t("agentFilesTab.deleteConfirm")}
                cancelLabel={t("common.cancel")}
                closeLabel={t("agentFilesTab.deleteClose")}
                tone="danger"
                loading={deleting}
                onConfirm={() => void remove()}
            />

            <SofaModal
                open={deleteBlocked !== null}
                onOpenChange={(next) => {
                    if (!next) setDeleteBlocked(null);
                }}
                title={t("agentFilesTab.documentDeleteBlockedTitle")}
                description={deleteBlocked?.file.name}
                closeLabel={t("agentFilesTab.documentDeleteBlockedClose")}
                size="md"
                id="poph-files-delete-blocked"
                className="poph-files__blocked-modal"
                footer={
                    <SofaButton variant="secondary" onClick={() => setDeleteBlocked(null)}>
                        {t("agentFilesTab.documentDeleteBlockedClose")}
                    </SofaButton>
                }
            >
                <div className="poph-files__blocked">
                    <p className="poph-files__blocked-body">
                        {t("agentFilesTab.documentDeleteBlockedBody")}
                    </p>
                    <ul
                        className="poph-files__blocked-flows"
                        aria-label={t("agentFilesTab.documentDeleteBlockedFlowsLabel")}
                    >
                        {deleteBlocked?.flows.map((flow) => (
                            <li key={flow.flow_id} className="poph-files__blocked-flow">
                                {flow.name}
                            </li>
                        ))}
                    </ul>
                </div>
            </SofaModal>

            {documentFile !== null ? (
                <DocumentFieldsModal
                    open
                    orgId={orgId}
                    agentId={agentId}
                    file={documentFile}
                    readOnly={!canWrite}
                    onClose={() => setDocumentFile(null)}
                />
            ) : null}
        </div>
    );
}
