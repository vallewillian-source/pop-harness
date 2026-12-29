import { useEffect, useId, useMemo, useRef, useState } from "react";
import {
    SofaButton,
    SofaCheckbox,
    SofaErrorState,
    SofaField,
    SofaInput,
    SofaModal,
    SofaSkeleton,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import {
    previewDocumentFields,
    type DocumentField,
    type DocumentPage,
    type DocumentPreviewValues,
} from "../../api/documentFields";
import { useI18n } from "../../i18n";
import { clampZoom } from "./geometry";
import { PdfPages } from "./PdfPages";
import type { PdfDocumentInfo } from "./pdf";

export type PreviewPanelProps = {
    open: boolean;
    orgId: string;
    agentId: string;
    file: { id: string; name: string };
    fields: DocumentField[];
    pages?: DocumentPage[];
    onClose: () => void;
};

type PreviewFailure =
    | { kind: "does_not_fit"; keys: string[] }
    | { kind: "network" }
    | { kind: "unsupported" }
    | { kind: "invalid" }
    | { kind: "other" };

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

function sampleValues(fields: readonly DocumentField[]): DocumentPreviewValues {
    const values: DocumentPreviewValues = {};
    for (const field of fields) {
        values[field.key] = field.type === "boolean" ? true : field.label;
    }
    return values;
}

function fitKeys(details: unknown): string[] {
    if (details === null || typeof details !== "object") return [];
    const raw = (details as { fields?: unknown }).fields;
    if (!Array.isArray(raw)) return [];
    return raw.filter((item): item is string => typeof item === "string");
}

function classifyFailure(error: unknown): PreviewFailure {
    if (error instanceof ApiError) {
        if (error.code === "text_does_not_fit") {
            return { kind: "does_not_fit", keys: fitKeys(error.details) };
        }
        if (error.code === "document_unsupported") return { kind: "unsupported" };
        if (error.status === 0 || error.code === "network" || error.status >= 500) {
            return { kind: "network" };
        }
        if (error.status === 422 || error.code === "invalid_document_fields") {
            return { kind: "invalid" };
        }
        return { kind: "other" };
    }
    return { kind: "network" };
}

const EMPTY_PAGES: DocumentPage[] = [];

function orderedFields(fields: readonly DocumentField[]): DocumentField[] {
    return fields
        .map((field, index) => ({ field, index }))
        .sort((a, b) => {
            if (a.field.page !== b.field.page) return a.field.page - b.field.page;
            if (a.field.y !== b.field.y) return a.field.y - b.field.y;
            if (a.field.x !== b.field.x) return a.field.x - b.field.x;
            return a.index - b.index;
        })
        .map((entry) => entry.field);
}

function groupByPage(
    fields: readonly DocumentField[],
): Array<{ page: number; fields: DocumentField[] }> {
    const groups: Array<{ page: number; fields: DocumentField[] }> = [];
    for (const field of fields) {
        const last = groups[groups.length - 1];
        if (last && last.page === field.page) {
            last.fields.push(field);
        } else {
            groups.push({ page: field.page, fields: [field] });
        }
    }
    return groups;
}

export function PreviewPanel({
    open,
    orgId,
    agentId,
    file,
    fields,
    pages = EMPTY_PAGES,
    onClose,
}: PreviewPanelProps) {
    const { translate: t } = useI18n();
    const baseId = useId();
    const stageRef = useRef<HTMLDivElement>(null);
    const [values, setValues] = useState<DocumentPreviewValues>(() => sampleValues(fields));
    const [pdf, setPdf] = useState<Uint8Array | null>(null);
    const [loading, setLoading] = useState(true);
    const [failure, setFailure] = useState<PreviewFailure | null>(null);
    const [retryTick, setRetryTick] = useState(0);
    const [pdfPages, setPdfPages] = useState<DocumentPage[]>(pages);
    const [zoom, setZoom] = useState(1);
    const requestRef = useRef(0);

    const groups = useMemo(() => groupByPage(orderedFields(fields)), [fields]);
    const labels = useMemo(() => {
        const result = new Map<string, string>();
        for (const field of fields) {
            result.set(
                field.key,
                field.label.trim() === "" ? t("documentFields.unnamedField") : field.label,
            );
        }
        return result;
    }, [fields, t]);

    const doesNotFit = useMemo(
        () => new Set(failure?.kind === "does_not_fit" ? failure.keys : []),
        [failure],
    );

    useEffect(() => {
        if (!open) return;
        const handler = (event: KeyboardEvent) => {
            if (event.key !== "Escape" || event.isComposing) return;
            event.preventDefault();
            event.stopPropagation();
            event.stopImmediatePropagation();
            onClose();
        };
        window.addEventListener("keydown", handler, true);
        return () => window.removeEventListener("keydown", handler, true);
    }, [open, onClose]);

    useEffect(() => {
        if (!open) return;
        let cancelled = false;
        setLoading(true);
        setFailure(null);
        const token = ++requestRef.current;
        const timer = window.setTimeout(() => {
            if (cancelled) return;
            previewDocumentFields(orgId, agentId, file.id, fields, values)
                .then((bytes) => {
                    if (cancelled || requestRef.current !== token) return;
                    setPdf(bytes);
                    setLoading(false);
                })
                .catch((error: unknown) => {
                    if (cancelled || requestRef.current !== token) return;
                    setPdf(null);
                    setFailure(classifyFailure(error));
                    setLoading(false);
                });
        }, 200);
        return () => {
            cancelled = true;
            window.clearTimeout(timer);
        };
    }, [open, orgId, agentId, file.id, fields, values, retryTick]);

    useEffect(() => {
        const stage = stageRef.current;
        if (!open || stage === null) return;
        const measure = () => {
            const width = stage.clientWidth;
            const maxPageWidth = Math.max(0, ...pdfPages.map((page) => page.width));
            if (width <= 0 || maxPageWidth <= 0) return;
            setZoom(clampZoom(Math.min(1, (width - 32) / maxPageWidth)));
        };
        measure();
        if (typeof ResizeObserver !== "undefined") {
            const observer = new ResizeObserver(measure);
            observer.observe(stage);
            return () => observer.disconnect();
        }
        window.addEventListener("resize", measure);
        return () => window.removeEventListener("resize", measure);
    }, [open, pdfPages]);

    function handleDocument(document: PdfDocumentInfo) {
        setPdfPages(
            document.pages.map((page) => ({
                number: page.number,
                width: page.width,
                height: page.height,
            })),
        );
    }

    function doesNotFitMessage(keys: readonly string[]): string {
        if (keys.length === 0) return t("agentFilesTab.previewFieldDoesNotFit");
        const names = keys.map((key) => labels.get(key) ?? key);
        if (names.length === 1) {
            return t("agentFilesTab.previewDoesNotFitOne", { name: names[0] ?? "" });
        }
        return t("agentFilesTab.previewDoesNotFitMany", { names: names.join(", ") });
    }

    function failureDescription(current: PreviewFailure): string {
        switch (current.kind) {
            case "does_not_fit":
                return doesNotFitMessage(current.keys);
            case "network":
                return t("agentFilesTab.previewNetworkError");
            case "unsupported":
                return t("agentFilesTab.previewUnsupportedError");
            case "invalid":
                return t("agentFilesTab.previewInvalidError");
            case "other":
                return t("agentFilesTab.previewErrorBody");
        }
    }

    function canRetry(current: PreviewFailure): boolean {
        return current.kind === "network" || current.kind === "other";
    }

    function updateText(key: string, value: string) {
        setValues((current) => ({ ...current, [key]: value }));
    }

    function updateToggle(key: string, checked: boolean) {
        setValues((current) => ({ ...current, [key]: checked }));
    }

    const errorTitle =
        failure?.kind === "does_not_fit"
            ? t("agentFilesTab.previewDoesNotFitTitle")
            : t("agentFilesTab.previewErrorTitle");

    return (
        <SofaModal
            open={open}
            onOpenChange={(nextOpen) => {
                if (!nextOpen) onClose();
            }}
            title={t("agentFilesTab.previewTitle")}
            description={file.name}
            closeLabel={t("documentFields.close")}
            size="full"
            id="poph-document-preview"
            className="poph-doc-preview-modal"
        >
            <div className="poph-doc-preview">
                <div className="poph-doc-preview__actions">
                    <span className="poph-doc-preview__hint">
                        {t("agentFilesTab.previewHint")}
                    </span>
                    <SofaButton variant="subtle" size="sm" onClick={onClose}>
                        {t("agentFilesTab.previewBack")}
                    </SofaButton>
                </div>
                <div className="poph-doc-preview__layout">
                    <div
                        className="poph-doc-preview__stage"
                        ref={stageRef}
                        role="region"
                        aria-label={t("agentFilesTab.previewPdfLabel")}
                        aria-busy={loading || undefined}
                    >
                        {loading ? (
                            <div
                                className="poph-doc-preview__skeleton"
                                role="status"
                                aria-busy="true"
                                aria-label={t("agentFilesTab.previewLoading")}
                            >
                                <div className="poph-doc-preview__skeleton-sheet">
                                    <SofaSkeleton height={22} width="42%" />
                                    <SofaSkeleton lines={6} height={14} />
                                </div>
                            </div>
                        ) : failure !== null ? (
                            <div className="poph-doc-preview__error-state">
                                <SofaErrorState
                                    title={errorTitle}
                                    description={failureDescription(failure)}
                                    retry={
                                        canRetry(failure)
                                            ? {
                                                  label: t("agentFilesTab.previewRetry"),
                                                  onClick: () => setRetryTick((value) => value + 1),
                                              }
                                            : undefined
                                    }
                                />
                            </div>
                        ) : pdf !== null ? (
                            <PdfPages
                                source={pdf}
                                zoom={zoom}
                                onDocument={handleDocument}
                                onError={() => setFailure({ kind: "other" })}
                                renderLoading={() => (
                                    <div
                                        className="poph-doc-preview__skeleton"
                                        role="status"
                                        aria-busy="true"
                                        aria-label={t("agentFilesTab.previewLoading")}
                                    >
                                        <div className="poph-doc-preview__skeleton-sheet">
                                            <SofaSkeleton height={22} width="42%" />
                                            <SofaSkeleton lines={6} height={14} />
                                        </div>
                                    </div>
                                )}
                                renderError={() => null}
                                pageLabel={(pageNumber) =>
                                    t("documentFields.pageLabel", { page: pageNumber })
                                }
                                className="poph-doc-preview__pages"
                            />
                        ) : null}
                    </div>
                    <aside
                        className="poph-doc-preview__side"
                        aria-label={t("agentFilesTab.previewValuesLabel")}
                    >
                        <div className="poph-doc-preview__side-scroll">
                            <h2 className="poph-doc-preview__side-title">
                                {t("agentFilesTab.previewValuesTitle")}
                            </h2>
                            {groups.length === 0 ? (
                                <p className="poph-doc-preview__side-hint">
                                    {t("agentFilesTab.previewNoFields")}
                                </p>
                            ) : (
                                groups.map((group) => {
                                    const headingId = `${baseId}-page-${group.page}`;
                                    return (
                                        <div
                                            key={group.page}
                                            className="poph-doc-preview__group"
                                            role="group"
                                            aria-labelledby={headingId}
                                        >
                                            <h3
                                                id={headingId}
                                                className="poph-doc-preview__group-title"
                                            >
                                                {t("documentFields.pageGroup", {
                                                    page: group.page,
                                                })}
                                            </h3>
                                            <div className="poph-doc-preview__fields">
                                                {group.fields.map((field) => {
                                                    const invalid = doesNotFit.has(field.key);
                                                    const label =
                                                        field.label.trim() === ""
                                                            ? t("documentFields.unnamedField")
                                                            : field.label;
                                                    const inputId = `${baseId}-${field.key}`;
                                                    return (
                                                        <div
                                                            key={field.key}
                                                            className="poph-doc-preview__field"
                                                            data-field-key={field.key}
                                                            data-invalid={invalid || undefined}
                                                        >
                                                            {field.type === "boolean" ? (
                                                                <SofaCheckbox
                                                                    id={inputId}
                                                                    label={label}
                                                                    checked={
                                                                        values[field.key] === true
                                                                    }
                                                                    error={invalid}
                                                                    onChange={(event) =>
                                                                        updateToggle(
                                                                            field.key,
                                                                            event.target
                                                                                .checked,
                                                                        )
                                                                    }
                                                                />
                                                            ) : (
                                                                <SofaField
                                                                    label={label}
                                                                    error={
                                                                        invalid
                                                                            ? t(
                                                                                  "agentFilesTab.previewFieldDoesNotFit",
                                                                              )
                                                                            : undefined
                                                                    }
                                                                    htmlFor={inputId}
                                                                >
                                                                    {(control) => (
                                                                        <SofaInput
                                                                            {...withoutDescribedBy(
                                                                                control,
                                                                            )}
                                                                            value={
                                                                                typeof values[
                                                                                    field.key
                                                                                ] === "string"
                                                                                    ? (values[
                                                                                          field
                                                                                              .key
                                                                                      ] as string)
                                                                                    : ""
                                                                            }
                                                                            autoComplete="off"
                                                                            invalid={invalid}
                                                                            onChange={(event) =>
                                                                                updateText(
                                                                                    field.key,
                                                                                    event.target
                                                                                        .value,
                                                                                )
                                                                            }
                                                                        />
                                                                    )}
                                                                </SofaField>
                                                            )}
                                                        </div>
                                                    );
                                                })}
                                            </div>
                                        </div>
                                    );
                                })
                            )}
                        </div>
                    </aside>
                </div>
            </div>
        </SofaModal>
    );
}
