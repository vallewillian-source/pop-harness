import { useEffect, useRef, useState } from "react";
import { SofaErrorState, SofaModal } from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import {
    readDocumentContent,
    readDocumentFields,
    saveDocumentFields,
    type DocumentField,
    type DocumentFields,
} from "../../api/documentFields";
import { useI18n } from "../../i18n";
import {
    FieldsEditor,
    type DocumentUsedBy,
    type FieldsSaveRequest,
    type FieldsSaveState,
    type UnsupportedReason,
} from "./FieldsEditor";
import type { PageInfo } from "./fieldState";
import { PreviewPanel } from "./PreviewPanel";

export type DocumentFieldsFile = {
    id: string;
    name: string;
};

export type DocumentFieldsModalProps = {
    open: boolean;
    orgId: string;
    agentId: string;
    file: DocumentFieldsFile | null;
    readOnly?: boolean;
    onClose: () => void;
};

const EMPTY_FIELDS: DocumentField[] = [];
const EMPTY_PAGES: PageInfo[] = [];
const EMPTY_USED_BY: DocumentUsedBy[] = [];

function unsupportedReasonFrom(value: string | null): UnsupportedReason {
    if (
        value === "encrypted" ||
        value === "damaged" ||
        value === "not_pdf" ||
        value === "too_many_pages"
    ) {
        return value;
    }
    return "damaged";
}

export function DocumentFieldsModal({
    open,
    orgId,
    agentId,
    file,
    readOnly = false,
    onClose,
}: DocumentFieldsModalProps) {
    const { translate: t } = useI18n();
    const fileId = file?.id ?? null;
    const [data, setData] = useState<DocumentFields | null>(null);
    const [content, setContent] = useState<Uint8Array | null>(null);
    const [loading, setLoading] = useState(false);
    const [loadError, setLoadError] = useState<string | null>(null);
    const [saveState, setSaveState] = useState<FieldsSaveState>("idle");
    const [saveError, setSaveError] = useState<string | null>(null);
    const [previewOpen, setPreviewOpen] = useState(false);
    const [previewFields, setPreviewFields] = useState<DocumentField[] | null>(null);
    const [loadTick, setLoadTick] = useState(0);
    const loadRef = useRef(0);
    const saveRef = useRef(0);
    const retryRef = useRef<(() => void) | null>(null);

    function loadErrorMessage(failure: unknown): string {
        if (failure instanceof ApiError && (failure.status === 0 || failure.code === "network")) {
            return t("agentFilesTab.documentLoadErrorNetwork");
        }
        return t("agentFilesTab.documentLoadErrorBody");
    }

    function saveErrorMessage(failure: unknown): string | null {
        if (!(failure instanceof ApiError)) return null;
        if (failure.status === 0 || failure.code === "network") return null;
        if (failure.status === 403) return t("agentFilesTab.documentSavePermissionError");
        if (failure.status === 404) return t("agentFilesTab.documentSaveMissingError");
        if (failure.status === 422) return t("agentFilesTab.documentSaveInvalidError");
        return null;
    }

    useEffect(() => {
        if (!open || fileId === null) {
            loadRef.current += 1;
            saveRef.current += 1;
            setData(null);
            setContent(null);
            setLoading(false);
            setLoadError(null);
            setSaveState("idle");
            setSaveError(null);
            setPreviewOpen(false);
            setPreviewFields(null);
            retryRef.current = null;
            return;
        }
        let cancelled = false;
        const token = ++loadRef.current;
        setData(null);
        setContent(null);
        setLoading(true);
        setLoadError(null);
        setSaveState("idle");
        setSaveError(null);
        setPreviewOpen(false);
        setPreviewFields(null);
        retryRef.current = null;
        (async () => {
            try {
                const fields = await readDocumentFields(orgId, agentId, fileId);
                if (cancelled || loadRef.current !== token) return;
                setData(fields);
                if (fields.status === "ready") {
                    await new Promise<void>((resolve) => window.setTimeout(resolve, 0));
                    if (cancelled || loadRef.current !== token) return;
                    const bytes = await readDocumentContent(orgId, agentId, fileId);
                    if (cancelled || loadRef.current !== token) return;
                    setContent(bytes);
                }
            } catch (failure) {
                if (cancelled || loadRef.current !== token) return;
                setLoadError(loadErrorMessage(failure));
            } finally {
                if (!cancelled && loadRef.current === token) setLoading(false);
            }
        })();
        return () => {
            cancelled = true;
        };
    }, [open, orgId, agentId, fileId, loadTick]);

    async function reloadFields() {
        if (fileId === null) return;
        const token = ++loadRef.current;
        setSaveState("saving");
        setSaveError(null);
        retryRef.current = null;
        try {
            const next = await readDocumentFields(orgId, agentId, fileId);
            if (loadRef.current !== token) return;
            setData(next);
            if (next.status !== "ready") setContent(null);
            setPreviewFields(null);
            setSaveState("idle");
            setSaveError(null);
        } catch (failure) {
            if (loadRef.current !== token) return;
            setSaveState("error");
            setSaveError(saveErrorMessage(failure) ?? loadErrorMessage(failure));
            retryRef.current = () => void reloadFields();
        }
    }

    async function saveFields(request: FieldsSaveRequest) {
        if (fileId === null) return;
        const token = ++saveRef.current;
        setSaveState("saving");
        setSaveError(null);
        try {
            const saved = await saveDocumentFields(
                orgId,
                agentId,
                fileId,
                request.fields,
                request.version,
            );
            if (saveRef.current !== token) return;
            setData(saved);
            setPreviewFields(null);
            setSaveState("saved");
            setSaveError(null);
            retryRef.current = null;
        } catch (failure) {
            if (saveRef.current !== token) return;
            if (failure instanceof ApiError && failure.status === 412) {
                setSaveState("conflict");
                setSaveError(null);
                retryRef.current = null;
                return;
            }
            setSaveState("error");
            setSaveError(saveErrorMessage(failure));
            retryRef.current = () => void saveFields(request);
        }
    }

    if (!open || file === null) return null;

    if (loadError !== null && data === null) {
        return (
            <SofaModal
                open={open}
                onOpenChange={(nextOpen) => {
                    if (!nextOpen) onClose();
                }}
                title={t("documentFields.title")}
                description={file.name}
                closeLabel={t("documentFields.close")}
                size="full"
                id="poph-document-fields"
                className="poph-doc-fields-modal"
            >
                <div className="poph-doc-preview__error-state">
                    <SofaErrorState
                        title={t("agentFilesTab.documentLoadErrorTitle")}
                        description={loadError}
                        retry={{
                            label: t("documentFields.retry"),
                            onClick: () => setLoadTick((value) => value + 1),
                        }}
                    />
                </div>
            </SofaModal>
        );
    }

    const record = data;
    const ready = record?.status === "ready";
    const unsupported = record?.status === "unsupported" ? record.reason : null;

    return (
        <>
            <FieldsEditor
                open={open}
                fileName={file.name}
                source={ready && content !== null ? content : undefined}
                pages={record?.pages ?? EMPTY_PAGES}
                initialFields={record?.fields ?? EMPTY_FIELDS}
                version={record?.version ?? 1}
                readOnly={readOnly}
                loading={loading || record === null}
                unsupportedReason={
                    record?.status === "unsupported" ? unsupportedReasonFrom(unsupported) : null
                }
                saveState={saveState}
                saveError={saveError}
                usedBy={record?.used_by ?? EMPTY_USED_BY}
                signed={record?.signed ?? false}
                onSave={(request) => void saveFields(request)}
                onReload={() => void reloadFields()}
                onRetry={() => {
                    const action = retryRef.current;
                    action?.();
                }}
                onPreview={(fields) => {
                    setPreviewFields(fields);
                    setPreviewOpen(true);
                }}
                onClose={onClose}
            />
            {previewOpen && record !== null && ready ? (
                <PreviewPanel
                    open={previewOpen}
                    orgId={orgId}
                    agentId={agentId}
                    file={file}
                    fields={previewFields ?? record.fields}
                    pages={record.pages}
                    onClose={() => {
                        setPreviewOpen(false);
                        setPreviewFields(null);
                    }}
                />
            ) : null}
        </>
    );
}
