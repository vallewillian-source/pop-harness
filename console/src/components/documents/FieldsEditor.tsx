import {
    useCallback,
    useEffect,
    useId,
    useMemo,
    useReducer,
    useRef,
    useState,
    type KeyboardEvent as ReactKeyboardEvent,
    type PointerEvent as ReactPointerEvent,
    type ReactNode,
} from "react";
import {
    SofaBanner,
    SofaButton,
    SofaConfirmDialog,
    SofaErrorState,
    SofaModal,
    SofaSkeleton,
    SofaTag,
    SofaToastRegion,
    showToast,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import "../../styles/document-fields.css";
import { EditorToolbar, type EditorTool } from "./EditorToolbar";
import { FieldBox } from "./FieldBox";
import { FieldsPanel } from "./FieldsPanel";
import { PdfPages, type PdfPagesHandle } from "./PdfPages";
import type { PdfDocumentInfo, PdfLoadError, PdfPageInfo, PdfSource } from "./pdf";
import {
    clamp,
    clampFractionRect,
    clampZoom,
    normalizeFractionRect,
    resizeFractionRect,
    type FractionRect,
    type Point,
    type ResizeHandle,
    type Size,
} from "./geometry";
import {
    MAX_FIELDS,
    MAX_LABEL_LENGTH,
    MIN_FIELD_SIZE,
    createFieldsState,
    fieldKeyFromLabel,
    fieldRect,
    fieldsReducer,
    pageSizeFor,
    prepareFieldsForSave,
    type DocumentField,
    type FieldLabelError,
    type FieldType,
    type PageInfo,
} from "./fieldState";

export type UnsupportedReason = "encrypted" | "damaged" | "not_pdf" | "too_many_pages";

export type FieldsSaveState = "idle" | "saving" | "saved" | "conflict" | "error";

export type DocumentUsedBy = {
    flow_id: string;
    name: string;
};

export type FieldsSaveRequest = {
    fields: DocumentField[];
    version: number;
};

export type FieldsEditorProps = {
    open?: boolean;
    fileName: string;
    source?: PdfSource;
    pages?: PageInfo[];
    initialFields?: DocumentField[];
    version?: number;
    readOnly?: boolean;
    loading?: boolean;
    unsupportedReason?: UnsupportedReason | null;
    saveState?: FieldsSaveState;
    saveError?: string | null;
    usedBy?: readonly DocumentUsedBy[];
    signed?: boolean;
    onSave?: (request: FieldsSaveRequest) => void;
    onReload?: () => void;
    onRetry?: () => void;
    onPreview?: (fields: DocumentField[]) => void;
    onClose?: () => void;
};

export const MAX_DOCUMENT_PAGES = 200;

export const DEFAULT_FIELD_SIZE: Record<FieldType, Size> = {
    text: { width: 140, height: 20 },
    boolean: { width: 18, height: 18 },
};

const PAGE_PADDING = 16;
const DRAG_THRESHOLD_PX = 4;
const ZOOM_STEP = 0.25;
const EMPTY_FIELDS: DocumentField[] = [];

type DrawingState = {
    page: number;
    start: Point;
    current: Point;
};

type MoveInteraction = {
    kind: "move";
    key: string;
    page: PageInfo;
    startRect: FractionRect;
    currentRect: FractionRect;
    startClient: Point;
};

type ResizeInteraction = {
    kind: "resize";
    key: string;
    page: PageInfo;
    handle: ResizeHandle;
    startRect: FractionRect;
    currentRect: FractionRect;
    startClient: Point;
    anchor: Point;
};

type Interaction = MoveInteraction | ResizeInteraction;

function sortFields(fields: readonly DocumentField[]): DocumentField[] {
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

function fieldsSignature(fields: readonly DocumentField[]): string {
    return JSON.stringify(
        fields.map((field) => [
            field.key,
            field.label,
            field.type,
            field.page,
            field.x,
            field.y,
            field.w,
            field.h,
        ]),
    );
}

function displayLabelFor(field: DocumentField, drafts: Record<string, string>): string {
    return (drafts[field.key] ?? field.label).trim();
}

function computeLabelErrors(
    fields: readonly DocumentField[],
    drafts: Record<string, string>,
): Record<string, FieldLabelError | null> {
    const labels = fields.map((field) => ({
        key: field.key,
        label: displayLabelFor(field, drafts),
    }));
    const counts = new Map<string, number>();
    for (const item of labels) {
        if (item.label === "") continue;
        const lowered = item.label.toLowerCase();
        counts.set(lowered, (counts.get(lowered) ?? 0) + 1);
    }
    const errors: Record<string, FieldLabelError | null> = {};
    for (const item of labels) {
        if (item.label === "") {
            errors[item.key] = "empty";
        } else if (item.label.length > MAX_LABEL_LENGTH) {
            errors[item.key] = "too_long";
        } else if ((counts.get(item.label.toLowerCase()) ?? 0) > 1) {
            errors[item.key] = "duplicate";
        } else {
            errors[item.key] = null;
        }
    }
    return errors;
}

function rectsOverlap(a: FractionRect, b: FractionRect): boolean {
    const epsilon = 1e-6;
    return (
        a.x < b.x + b.w - epsilon &&
        a.x + a.w > b.x + epsilon &&
        a.y < b.y + b.h - epsilon &&
        a.y + a.h > b.y + epsilon
    );
}

function sameRect(a: FractionRect, b: FractionRect): boolean {
    return a.x === b.x && a.y === b.y && a.w === b.w && a.h === b.h;
}

function handleAnchor(rect: FractionRect, handle: ResizeHandle): Point {
    const x =
        handle === "w" || handle === "nw" || handle === "sw"
            ? rect.x
            : handle === "e" || handle === "ne" || handle === "se"
              ? rect.x + rect.w
              : rect.x;
    const y =
        handle === "n" || handle === "nw" || handle === "ne"
            ? rect.y
            : handle === "s" || handle === "sw" || handle === "se"
              ? rect.y + rect.h
              : rect.y;
    return { x, y };
}

function pointerToPageFraction(
    clientX: number,
    clientY: number,
    element: HTMLElement,
    page: PageInfo,
    zoom: number,
): Point {
    const rect = element.getBoundingClientRect();
    const displayWidth = page.width * zoom;
    const displayHeight = page.height * zoom;
    const width = rect.width > 0 ? rect.width : displayWidth;
    const height = rect.height > 0 ? rect.height : displayHeight;
    const left = rect.width > 0 ? rect.left : 0;
    const top = rect.height > 0 ? rect.top : 0;
    return {
        x: width > 0 ? clamp((clientX - left) / width, 0, 1) : 0,
        y: height > 0 ? clamp((clientY - top) / height, 0, 1) : 0,
    };
}

function defaultRectAt(point: Point, type: FieldType, page: PageInfo): FractionRect {
    const size = DEFAULT_FIELD_SIZE[type];
    const w = page.width > 0 ? size.width / page.width : 0;
    const h = page.height > 0 ? size.height / page.height : 0;
    return clampFractionRect(
        { x: point.x - w / 2, y: point.y - h / 2, w, h },
        MIN_FIELD_SIZE[type],
        page,
    );
}

function draggedRect(
    start: Point,
    end: Point,
    type: FieldType,
    page: PageInfo,
): FractionRect {
    const raw = normalizeFractionRect({
        x: start.x,
        y: start.y,
        w: end.x - start.x,
        h: end.y - start.y,
    });
    return clampFractionRect(raw, MIN_FIELD_SIZE[type], page);
}

function isTextEntryTarget(target: EventTarget | null): boolean {
    if (!(target instanceof HTMLElement)) return false;
    const tag = target.tagName;
    return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable;
}

function PageSkeleton({ label }: { label: string }) {
    return (
        <div
            className="poph-doc-fields__page-skeleton"
            role="status"
            aria-busy="true"
            aria-label={label}
        >
            <div className="poph-doc-fields__page-skeleton-sheet">
                <SofaSkeleton height={22} width="42%" />
                <SofaSkeleton lines={5} height={14} />
            </div>
        </div>
    );
}

export function FieldsEditor({
    open = true,
    fileName,
    source,
    pages: pagesProp,
    initialFields,
    version = 1,
    readOnly = false,
    loading = false,
    unsupportedReason = null,
    saveState = "idle",
    saveError = null,
    usedBy = [],
    signed = false,
    onSave,
    onReload,
    onRetry,
    onPreview,
    onClose,
}: FieldsEditorProps) {
    const { translate: t } = useI18n();
    const baseId = useId();
    const nameInputId = `${baseId}-field-name`;
    const stageRef = useRef<HTMLDivElement>(null);
    const pdfRef = useRef<PdfPagesHandle>(null);
    const initialFieldsValue = initialFields ?? EMPTY_FIELDS;

    const [state, dispatch] = useReducer(fieldsReducer, undefined, () =>
        createFieldsState(pagesProp ?? [], initialFieldsValue),
    );
    const stateRef = useRef(state);
    stateRef.current = state;

    const [zoom, setZoom] = useState(1);
    const zoomRef = useRef(zoom);
    zoomRef.current = zoom;
    const [tool, setTool] = useState<EditorTool>("select");
    const toolRef = useRef(tool);
    toolRef.current = tool;
    const [activePage, setActivePage] = useState(1);
    const [documentReady, setDocumentReady] = useState(false);
    const [loadFailure, setLoadFailure] = useState<UnsupportedReason | null>(null);
    const [drawing, setDrawing] = useState<DrawingState | null>(null);
    const drawingActiveRef = useRef(false);
    drawingActiveRef.current = drawing !== null;
    const [interaction, setInteraction] = useState<Interaction | null>(null);
    const [labelDrafts, setLabelDrafts] = useState<Record<string, string>>({});
    const labelDraftsRef = useRef(labelDrafts);
    labelDraftsRef.current = labelDrafts;
    const [announcement, setAnnouncement] = useState("");
    const [confirmDiscardOpen, setConfirmDiscardOpen] = useState(false);
    const confirmOpenRef = useRef(confirmDiscardOpen);
    confirmOpenRef.current = confirmDiscardOpen;
    const [savedFields, setSavedFields] = useState<DocumentField[]>(initialFieldsValue);
    const [focusTick, setFocusTick] = useState(0);
    const pendingFocusKeyRef = useRef<string | null>(null);
    const activePointerCleanupRef = useRef<(() => void) | null>(null);
    const previousSaveStateRef = useRef(saveState);
    const loadedPropsRef = useRef({ fields: initialFieldsValue, pages: pagesProp });
    const previousSelectionRef = useRef<string | null>(null);
    const previousOpenRef = useRef(open);
    const previousSourceRef = useRef(source);

    const locked = saveState === "saving";
    const lockedRef = useRef(locked);
    lockedRef.current = locked;
    const readOnlyRef = useRef(readOnly);
    readOnlyRef.current = readOnly;
    const dirtyRef = useRef(false);
    const unsupported = unsupportedReason ?? loadFailure;
    const isUnsupported = unsupported !== null;
    const orderedFields = useMemo(() => sortFields(state.fields), [state.fields]);
    const selectedField = orderedFields.find((field) => field.key === state.selectedKey) ?? null;
    const labels = useMemo(() => {
        const map: Record<string, string> = {};
        for (const field of state.fields) {
            map[field.key] = labelDrafts[field.key] ?? field.label;
        }
        return map;
    }, [state.fields, labelDrafts]);
    const labelErrors = useMemo(
        () => computeLabelErrors(state.fields, labelDrafts),
        [state.fields, labelDrafts],
    );
    const effectiveFields = useMemo(
        () => state.fields.map((field) => ({ ...field, label: displayLabelFor(field, labelDrafts) })),
        [state.fields, labelDrafts],
    );
    const dirty = useMemo(
        () => fieldsSignature(effectiveFields) !== fieldsSignature(savedFields),
        [effectiveFields, savedFields],
    );
    dirtyRef.current = dirty;
    const pageCount = state.pages.length;
    const currentPage = pageCount === 0 ? 1 : clamp(activePage, 1, pageCount);
    const panelLoading = loading || (!documentReady && !isUnsupported);
    const toolbarDisabled = loading || (!documentReady && !isUnsupported);

    const selectedRect =
        selectedField === null
            ? null
            : interaction !== null && interaction.key === selectedField.key
              ? interaction.currentRect
              : fieldRect(selectedField);
    const overlapNames =
        selectedField === null || selectedRect === null
            ? []
            : orderedFields
                  .filter(
                      (other) =>
                          other.key !== selectedField.key &&
                          other.page === selectedField.page &&
                          rectsOverlap(
                              interaction !== null && interaction.key === other.key
                                  ? interaction.currentRect
                                  : fieldRect(other),
                              selectedRect,
                          ),
                  )
                  .map((other) => {
                      const name = displayLabelFor(other, labelDrafts);
                      return name === "" ? t("documentFields.unnamedField") : name;
                  });

    const stopActivePointer = useCallback(() => {
        const cleanup = activePointerCleanupRef.current;
        activePointerCleanupRef.current = null;
        cleanup?.();
    }, []);

    useEffect(() => {
        return () => {
            const cleanup = activePointerCleanupRef.current;
            activePointerCleanupRef.current = null;
            cleanup?.();
        };
    }, []);

    useEffect(() => {
        if (!open) return;
        if (!loading && !readOnly && !isUnsupported) return;
        stopActivePointer();
        setInteraction(null);
        setDrawing(null);
        if (tool !== "select") setTool("select");
    }, [open, loading, readOnly, locked, isUnsupported, tool, stopActivePointer]);

    useEffect(() => {
        const previous = previousOpenRef.current;
        previousOpenRef.current = open;
        if (open && !previous) {
            dispatch({ type: "load", pages: pagesProp ?? [], fields: initialFieldsValue });
            setLabelDrafts({});
            setSavedFields(initialFieldsValue);
            setInteraction(null);
            setDrawing(null);
            setTool("select");
            setConfirmDiscardOpen(false);
            setAnnouncement("");
        }
    }, [open, pagesProp, initialFieldsValue]);

    useEffect(() => {
        const previous = previousSaveStateRef.current;
        previousSaveStateRef.current = saveState;
        if (saveState === "saved" && previous !== "saved") {
            setSavedFields(effectiveFields);
            setLabelDrafts((drafts) => {
                const next = { ...drafts };
                for (const field of stateRef.current.fields) {
                    const draft = next[field.key];
                    if (draft !== undefined && draft.trim() === field.label) delete next[field.key];
                }
                return next;
            });
            showToast({
                tone: "success",
                title: t("documentFields.savedToast"),
                dismissLabel: t("documentFields.toastClose"),
            });
        }
    }, [saveState, effectiveFields, t]);

    useEffect(() => {
        const loaded = loadedPropsRef.current;
        if (loaded.fields === initialFieldsValue && loaded.pages === pagesProp) return;
        loadedPropsRef.current = { fields: initialFieldsValue, pages: pagesProp };
        dispatch({ type: "load", pages: pagesProp ?? [], fields: initialFieldsValue });
        setLabelDrafts({});
        setSavedFields(initialFieldsValue);
        setInteraction(null);
        setDrawing(null);
        setTool("select");
        setAnnouncement("");
    }, [initialFieldsValue, pagesProp]);

    useEffect(() => {
        if (state.selectedKey === previousSelectionRef.current) return;
        previousSelectionRef.current = state.selectedKey;
        if (state.selectedKey === null) {
            setAnnouncement(t("documentFields.announceDeselected"));
            return;
        }
        const field = state.fields.find((item) => item.key === state.selectedKey);
        if (field === undefined) return;
        const name =
            displayLabelFor(field, labelDraftsRef.current) || t("documentFields.unnamedField");
        setAnnouncement(t("documentFields.announceSelected", { name }));
    }, [state.selectedKey, state.fields, t]);

    useEffect(() => {
        const key = pendingFocusKeyRef.current;
        if (key === null || state.selectedKey !== key) return;
        pendingFocusKeyRef.current = null;
        const input = document.getElementById(nameInputId);
        if (input instanceof HTMLInputElement && !input.disabled) {
            input.focus();
            input.select();
        }
    }, [focusTick, state.selectedKey, nameInputId]);

    useEffect(() => {
        if (pageCount === 0) return;
        setActivePage((current) => clamp(current, 1, pageCount));
    }, [pageCount]);

    useEffect(() => {
        if (previousSourceRef.current === source) return;
        previousSourceRef.current = source;
        setDocumentReady(false);
        setLoadFailure(null);
    }, [source]);

    const requestNameFocus = useCallback((key: string) => {
        pendingFocusKeyRef.current = key;
        setFocusTick((value) => value + 1);
    }, []);

    const requestClose = useCallback(() => {
        if (confirmOpenRef.current || lockedRef.current) return;
        if (readOnlyRef.current || !dirtyRef.current) {
            onClose?.();
            return;
        }
        setConfirmDiscardOpen(true);
    }, [onClose]);

    useEffect(() => {
        if (!open) return;
        function handleEscape(event: KeyboardEvent) {
            if (event.key !== "Escape" || event.isComposing) return;
            if (confirmOpenRef.current) return;
            event.preventDefault();
            event.stopPropagation();
            event.stopImmediatePropagation();
            if (lockedRef.current) return;
            if (toolRef.current !== "select" || drawingActiveRef.current) {
                stopActivePointer();
                setDrawing(null);
                setTool("select");
                return;
            }
            if (stateRef.current.selectedKey !== null) {
                dispatch({ type: "select", key: null });
                return;
            }
            requestClose();
        }
        document.addEventListener("keydown", handleEscape, true);
        return () => document.removeEventListener("keydown", handleEscape, true);
    }, [open, requestClose, stopActivePointer]);

    const handleDocument = useCallback((document: PdfDocumentInfo) => {
        const nextPages: PageInfo[] = document.pages.map((page) => ({
            number: page.number,
            width: page.width,
            height: page.height,
        }));
        setDocumentReady(true);
        setLoadFailure(null);
        dispatch({ type: "load", pages: nextPages, fields: stateRef.current.fields });
        const container = stageRef.current?.querySelector(".poph-pdf-pages") as HTMLElement | null;
        const width = container?.clientWidth ?? stageRef.current?.clientWidth ?? 0;
        const maxPageWidth = Math.max(0, ...nextPages.map((page) => page.width));
        if (width > 0 && maxPageWidth > 0) {
            const available = width - PAGE_PADDING * 2;
            const fit = clampZoom(available / maxPageWidth);
            setZoom((current) => (current === 1 && fit < 1 ? fit : current));
        }
    }, []);

    const handlePdfError = useCallback((error: PdfLoadError) => {
        setDocumentReady(false);
        setLoadFailure(error.code);
        stopActivePointer();
        setInteraction(null);
        setDrawing(null);
        setTool("select");
    }, [stopActivePointer]);

    const handleActivePage = useCallback((pageNumber: number) => {
        setActivePage((current) => (current === pageNumber ? current : pageNumber));
    }, []);

    function goToPage(pageNumber: number) {
        if (state.pages.length === 0) return;
        const target = clamp(Math.round(pageNumber), 1, state.pages.length);
        setActivePage(target);
        pdfRef.current?.scrollToPage(target);
    }

    function zoomIn() {
        setZoom((current) => clampZoom(current + ZOOM_STEP));
    }

    function zoomOut() {
        setZoom((current) => clampZoom(current - ZOOM_STEP));
    }

    function fitZoom() {
        const container = stageRef.current?.querySelector(".poph-pdf-pages") as HTMLElement | null;
        const width =
            container !== null && container.clientWidth > 0
                ? container.clientWidth
                : (stageRef.current?.clientWidth ?? 0);
        const maxPageWidth = Math.max(0, ...state.pages.map((page) => page.width));
        if (width <= 0 || maxPageWidth <= 0) {
            setZoom(1);
            return;
        }
        setZoom(clampZoom((width - PAGE_PADDING * 2) / maxPageWidth));
    }

    function nextDefaultLabel(): string {
        const taken = new Set(
            stateRef.current.fields.flatMap((field) => [
                field.label.trim().toLowerCase(),
                displayLabelFor(field, labelDraftsRef.current).toLowerCase(),
            ]),
        );
        let number = 1;
        while (true) {
            const candidate = t("documentFields.defaultFieldName", { number });
            if (!taken.has(candidate.trim().toLowerCase())) return candidate;
            number += 1;
        }
    }

    function createFieldAt(type: FieldType, pageNumber: number, rect: FractionRect) {
        if (readOnlyRef.current || lockedRef.current) return;
        const page = pageSizeFor(stateRef.current.pages, pageNumber);
        if (page === null) return;
        if (stateRef.current.fields.length >= MAX_FIELDS) return;
        const label = nextDefaultLabel();
        const key = fieldKeyFromLabel(label, [
            ...stateRef.current.fields.map((field) => field.key),
            ...stateRef.current.persistedKeys,
        ]);
        dispatch({
            type: "create",
            field: { label, type, page: pageNumber, rect: clampFractionRect(rect, MIN_FIELD_SIZE[type], page) },
        });
        setTool("select");
        setDrawing(null);
        requestNameFocus(key);
    }

    function createFieldAtCenter(type: FieldType) {
        if (readOnly || locked || state.pages.length === 0) return;
        const page = pageSizeFor(state.pages, currentPage);
        if (page === null) return;
        createFieldAt(type, page.number, defaultRectAt({ x: 0.5, y: 0.5 }, type, page));
    }

    function selectFieldFromPanel(key: string) {
        const field = state.fields.find((item) => item.key === key);
        if (field === undefined) return;
        stopActivePointer();
        setDrawing(null);
        if (tool !== "select") setTool("select");
        dispatch({ type: "select", key });
        if (field.page !== currentPage) goToPage(field.page);
    }

    function clearSelection() {
        if (locked || tool !== "select") return;
        if (state.selectedKey !== null) dispatch({ type: "select", key: null });
    }

    function handleRename(key: string, raw: string) {
        if (readOnly || locked) return;
        const nextDrafts = { ...labelDrafts, [key]: raw };
        setLabelDrafts(nextDrafts);
        const errors = computeLabelErrors(state.fields, nextDrafts);
        if (errors[key] === null || errors[key] === undefined) {
            dispatch({ type: "rename", key, label: raw });
        }
    }

    function handleNameBlur(key: string) {
        if (readOnly || locked) return;
        const raw = labelDrafts[key];
        if (raw === undefined) return;
        const field = state.fields.find((item) => item.key === key);
        if (field !== undefined && raw.trim() === field.label) {
            setLabelDrafts((drafts) => {
                const next = { ...drafts };
                delete next[key];
                return next;
            });
        }
    }

    function handleChangeType(key: string, type: FieldType) {
        if (readOnly || locked) return;
        dispatch({ type: "changeType", key, fieldType: type });
    }

    function handleDeleteField(key: string) {
        if (readOnly || locked) return;
        if (!state.fields.some((field) => field.key === key)) return;
        stopActivePointer();
        setInteraction(null);
        setDrawing(null);
        setLabelDrafts((drafts) => {
            if (!(key in drafts)) return drafts;
            const next = { ...drafts };
            delete next[key];
            return next;
        });
        dispatch({ type: "delete", key });
    }

    function performUndo() {
        if (readOnly || locked) return;
        stopActivePointer();
        setInteraction(null);
        setDrawing(null);
        setLabelDrafts({});
        dispatch({ type: "undo" });
    }

    function performRedo() {
        if (readOnly || locked) return;
        stopActivePointer();
        setInteraction(null);
        setDrawing(null);
        setLabelDrafts({});
        dispatch({ type: "redo" });
    }

    function moveFieldByKey(field: DocumentField, key: string, stepPt: number) {
        if (readOnly || locked) return;
        const page = pageSizeFor(state.pages, field.page);
        if (page === null) return;
        let dx = 0;
        let dy = 0;
        if (key === "ArrowLeft") dx = -stepPt / page.width;
        else if (key === "ArrowRight") dx = stepPt / page.width;
        else if (key === "ArrowUp") dy = -stepPt / page.height;
        else if (key === "ArrowDown") dy = stepPt / page.height;
        else return;
        const rect = clampFractionRect(
            { x: field.x + dx, y: field.y + dy, w: field.w, h: field.h },
            MIN_FIELD_SIZE[field.type],
            page,
        );
        dispatch({ type: "move", key: field.key, x: rect.x, y: rect.y });
        const name = displayLabelFor(field, labelDrafts) || t("documentFields.unnamedField");
        setAnnouncement(
            t("documentFields.announceMoved", {
                name,
                x: Math.round(rect.x * 100),
                y: Math.round(rect.y * 100),
            }),
        );
    }

    function resizeFieldByKey(field: DocumentField, key: string, stepPt: number) {
        if (readOnly || locked) return;
        const page = pageSizeFor(state.pages, field.page);
        if (page === null) return;
        let dw = 0;
        let dh = 0;
        if (key === "ArrowRight") dw = stepPt / page.width;
        else if (key === "ArrowLeft") dw = -stepPt / page.width;
        else if (key === "ArrowDown") dh = stepPt / page.height;
        else if (key === "ArrowUp") dh = -stepPt / page.height;
        else return;
        const minimum = MIN_FIELD_SIZE[field.type];
        const minW = page.width > 0 ? Math.min(1, minimum.width / page.width) : 0;
        const minH = page.height > 0 ? Math.min(1, minimum.height / page.height) : 0;
        const w = clamp(field.w + dw, minW, Math.max(minW, 1 - field.x));
        const h = clamp(field.h + dh, minH, Math.max(minH, 1 - field.y));
        const rect = clampFractionRect(
            { x: field.x, y: field.y, w, h },
            minimum,
            page,
        );
        dispatch({ type: "resize", key: field.key, rect });
        const name = displayLabelFor(field, labelDrafts) || t("documentFields.unnamedField");
        setAnnouncement(
            t("documentFields.announceResized", {
                name,
                w: Math.round(rect.w * 100),
                h: Math.round(rect.h * 100),
            }),
        );
    }

    function currentFields(): DocumentField[] {
        return state.fields.map((field) => ({
            ...field,
            label: displayLabelFor(field, labelDrafts),
        }));
    }

    function handlePreview() {
        if (readOnly || loading || isUnsupported || locked) return;
        const prepared = prepareFieldsForSave(currentFields(), state.persistedKeys);
        onPreview?.(prepared.fields);
    }

    function handleSave() {
        if (
            readOnly ||
            loading ||
            isUnsupported ||
            locked ||
            saveState === "conflict" ||
            onSave === undefined
        ) {
            return;
        }
        const errors = computeLabelErrors(state.fields, labelDrafts);
        const firstError = orderedFields.find((field) => errors[field.key] != null) ?? null;
        if (firstError !== null) {
            dispatch({ type: "select", key: firstError.key });
            goToPage(firstError.page);
            requestNameFocus(firstError.key);
            return;
        }
        const prepared = prepareFieldsForSave(currentFields(), state.persistedKeys);
        onSave({ fields: prepared.fields, version });
        dispatch({ type: "persist", mapping: prepared.mapping });
        setLabelDrafts((drafts) => {
            let changed = false;
            const next: Record<string, string> = {};
            for (const [key, value] of Object.entries(drafts)) {
                const target = prepared.mapping[key] ?? key;
                if (target !== key) changed = true;
                next[target] = value;
            }
            return changed ? next : drafts;
        });
        const pendingKey = pendingFocusKeyRef.current;
        if (pendingKey !== null) {
            pendingFocusKeyRef.current = prepared.mapping[pendingKey] ?? pendingKey;
        }
    }

    function handleRetry() {
        if (onRetry !== undefined) {
            onRetry();
            return;
        }
        handleSave();
    }

    function handleDocumentKeyDown(event: KeyboardEvent) {
        if (!open || confirmOpenRef.current || event.defaultPrevented) return;
        const key = event.key;
        if (key === "Escape") return;
        const ctrl = event.ctrlKey || event.metaKey;
        const editable = isTextEntryTarget(event.target);
        if (ctrl) {
            if (editable) return;
            const lower = key.toLowerCase();
            if (lower === "z") {
                event.preventDefault();
                if (readOnly || locked) return;
                if (event.shiftKey) performRedo();
                else performUndo();
                return;
            }
            if (key === "+" || key === "=" || event.code === "NumpadAdd") {
                event.preventDefault();
                zoomIn();
                return;
            }
            if (key === "-" || key === "_" || event.code === "NumpadSubtract") {
                event.preventDefault();
                zoomOut();
                return;
            }
            if (key === "0" || event.code === "Numpad0") {
                event.preventDefault();
                setZoom(1);
                return;
            }
            return;
        }
        if (editable) return;
        if (readOnly || locked || loading || isUnsupported) return;
        if (!event.altKey && !event.metaKey) {
            const lower = key.toLowerCase();
            if (lower === "t") {
                event.preventDefault();
                setTool("text");
                return;
            }
            if (lower === "m") {
                event.preventDefault();
                setTool("boolean");
                return;
            }
        }
        if (key === "Enter" && tool !== "select") {
            event.preventDefault();
            createFieldAtCenter(tool === "text" ? "text" : "boolean");
            return;
        }
        if (key === "Delete" && state.selectedKey !== null) {
            event.preventDefault();
            handleDeleteField(state.selectedKey);
            return;
        }
        if (selectedField !== null && key.startsWith("Arrow")) {
            event.preventDefault();
            const step = event.shiftKey ? 10 : 1;
            if (event.altKey) resizeFieldByKey(selectedField, key, step);
            else moveFieldByKey(selectedField, key, step);
        }
    }

    function handleFieldKeyDown(
        event: ReactKeyboardEvent<HTMLDivElement>,
        field: DocumentField,
    ) {
        if (event.defaultPrevented) return;
        const key = event.key;
        if (key === "Enter" && !event.ctrlKey && !event.metaKey && !event.altKey) {
            if (readOnly || locked) return;
            event.preventDefault();
            event.stopPropagation();
            dispatch({ type: "select", key: field.key });
            requestNameFocus(field.key);
            return;
        }
        if (readOnly || locked) return;
        if (key === "Delete") {
            event.preventDefault();
            event.stopPropagation();
            handleDeleteField(field.key);
            return;
        }
        if (key.startsWith("Arrow")) {
            event.preventDefault();
            event.stopPropagation();
            const step = event.shiftKey ? 10 : 1;
            if (event.altKey) resizeFieldByKey(field, key, step);
            else moveFieldByKey(field, key, step);
        }
    }

    function beginMove(
        event: ReactPointerEvent<HTMLDivElement>,
        field: DocumentField,
        rect: FractionRect,
        page: PageInfo,
    ) {
        if (readOnly || locked || tool !== "select" || interaction !== null) return;
        const displayWidth = page.width * zoom;
        const displayHeight = page.height * zoom;
        if (displayWidth <= 0 || displayHeight <= 0) return;
        stopActivePointer();
        const startClient = { x: event.clientX, y: event.clientY };
        const startRect = { ...rect };
        const pointerId = event.pointerId;
        let finalRect = startRect;
        setInteraction({
            kind: "move",
            key: field.key,
            page,
            startRect,
            currentRect: startRect,
            startClient,
        });
        const cleanup = () => {
            window.removeEventListener("pointermove", onPointerMove);
            window.removeEventListener("pointerup", onPointerUp);
            window.removeEventListener("pointercancel", onPointerCancel);
        };
        const onPointerMove = (nativeEvent: PointerEvent) => {
            if (
                pointerId !== undefined &&
                nativeEvent.pointerId !== undefined &&
                nativeEvent.pointerId !== pointerId
            ) {
                return;
            }
            const dx = (nativeEvent.clientX - startClient.x) / displayWidth;
            const dy = (nativeEvent.clientY - startClient.y) / displayHeight;
            finalRect = clampFractionRect(
                { x: startRect.x + dx, y: startRect.y + dy, w: startRect.w, h: startRect.h },
                MIN_FIELD_SIZE[field.type],
                page,
            );
            setInteraction({
                kind: "move",
                key: field.key,
                page,
                startRect,
                currentRect: finalRect,
                startClient,
            });
        };
        const finish = (commit: boolean) => {
            cleanup();
            activePointerCleanupRef.current = null;
            setInteraction(null);
            if (!commit) return;
            if (finalRect.x === startRect.x && finalRect.y === startRect.y) return;
            dispatch({ type: "move", key: field.key, x: finalRect.x, y: finalRect.y });
            const name = displayLabelFor(field, labelDrafts) || t("documentFields.unnamedField");
            setAnnouncement(
                t("documentFields.announceMoved", {
                    name,
                    x: Math.round(finalRect.x * 100),
                    y: Math.round(finalRect.y * 100),
                }),
            );
        };
        const onPointerUp = () => finish(true);
        const onPointerCancel = () => finish(false);
        activePointerCleanupRef.current = cleanup;
        window.addEventListener("pointermove", onPointerMove);
        window.addEventListener("pointerup", onPointerUp);
        window.addEventListener("pointercancel", onPointerCancel);
    }

    function beginResize(
        event: ReactPointerEvent<HTMLSpanElement>,
        field: DocumentField,
        rect: FractionRect,
        handle: ResizeHandle,
        page: PageInfo,
    ) {
        if (readOnly || locked || tool !== "select" || interaction !== null) return;
        const displayWidth = page.width * zoom;
        const displayHeight = page.height * zoom;
        if (displayWidth <= 0 || displayHeight <= 0) return;
        stopActivePointer();
        const startClient = { x: event.clientX, y: event.clientY };
        const startRect = { ...rect };
        const anchor = handleAnchor(startRect, handle);
        const pointerId = event.pointerId;
        let finalRect = startRect;
        setInteraction({
            kind: "resize",
            key: field.key,
            page,
            handle,
            startRect,
            currentRect: startRect,
            startClient,
            anchor,
        });
        const cleanup = () => {
            window.removeEventListener("pointermove", onPointerMove);
            window.removeEventListener("pointerup", onPointerUp);
            window.removeEventListener("pointercancel", onPointerCancel);
        };
        const onPointerMove = (nativeEvent: PointerEvent) => {
            if (
                pointerId !== undefined &&
                nativeEvent.pointerId !== undefined &&
                nativeEvent.pointerId !== pointerId
            ) {
                return;
            }
            const dx = (nativeEvent.clientX - startClient.x) / displayWidth;
            const dy = (nativeEvent.clientY - startClient.y) / displayHeight;
            finalRect = clampFractionRect(
                resizeFractionRect(
                    startRect,
                    handle,
                    { x: anchor.x + dx, y: anchor.y + dy },
                    MIN_FIELD_SIZE[field.type],
                    page,
                ),
                MIN_FIELD_SIZE[field.type],
                page,
            );
            setInteraction({
                kind: "resize",
                key: field.key,
                page,
                handle,
                startRect,
                currentRect: finalRect,
                startClient,
                anchor,
            });
        };
        const finish = (commit: boolean) => {
            cleanup();
            activePointerCleanupRef.current = null;
            setInteraction(null);
            if (!commit) return;
            if (sameRect(finalRect, startRect)) return;
            dispatch({ type: "resize", key: field.key, rect: finalRect });
            const name = displayLabelFor(field, labelDrafts) || t("documentFields.unnamedField");
            setAnnouncement(
                t("documentFields.announceResized", {
                    name,
                    w: Math.round(finalRect.w * 100),
                    h: Math.round(finalRect.h * 100),
                }),
            );
        };
        const onPointerUp = () => finish(true);
        const onPointerCancel = () => finish(false);
        activePointerCleanupRef.current = cleanup;
        window.addEventListener("pointermove", onPointerMove);
        window.addEventListener("pointerup", onPointerUp);
        window.addEventListener("pointercancel", onPointerCancel);
    }

    function startDrawing(event: ReactPointerEvent<HTMLDivElement>, pageInfo: PdfPageInfo) {
        if (readOnly || locked || tool === "select" || interaction !== null) return;
        if (event.button !== 0 && event.button !== undefined) return;
        event.preventDefault();
        event.stopPropagation();
        stopActivePointer();
        const layer = event.currentTarget;
        const page: PageInfo = {
            number: pageInfo.number,
            width: pageInfo.width,
            height: pageInfo.height,
        };
        const fieldType: FieldType = tool === "text" ? "text" : "boolean";
        const startClient = { x: event.clientX, y: event.clientY };
        const start = pointerToPageFraction(
            startClient.x,
            startClient.y,
            layer,
            page,
            zoom,
        );
        let current = start;
        const pointerId = event.pointerId;
        setDrawing({ page: page.number, start, current });
        const cleanup = () => {
            window.removeEventListener("pointermove", onPointerMove);
            window.removeEventListener("pointerup", onPointerUp);
            window.removeEventListener("pointercancel", onPointerCancel);
        };
        const onPointerMove = (nativeEvent: PointerEvent) => {
            if (
                pointerId !== undefined &&
                nativeEvent.pointerId !== undefined &&
                nativeEvent.pointerId !== pointerId
            ) {
                return;
            }
            current = pointerToPageFraction(
                nativeEvent.clientX,
                nativeEvent.clientY,
                layer,
                page,
                zoom,
            );
            setDrawing({ page: page.number, start, current });
        };
        const finish = (commit: boolean) => {
            cleanup();
            activePointerCleanupRef.current = null;
            setDrawing(null);
            if (!commit) return;
            const isClick =
                Math.hypot(
                    (current.x - start.x) * page.width * zoom,
                    (current.y - start.y) * page.height * zoom,
                ) < DRAG_THRESHOLD_PX;
            const rect = isClick
                ? defaultRectAt(start, fieldType, page)
                : draggedRect(start, current, fieldType, page);
            createFieldAt(fieldType, page.number, rect);
        };
        const onPointerUp = () => finish(true);
        const onPointerCancel = () => finish(false);
        activePointerCleanupRef.current = cleanup;
        window.addEventListener("pointermove", onPointerMove);
        window.addEventListener("pointerup", onPointerUp);
        window.addEventListener("pointercancel", onPointerCancel);
    }

    function renderPageOverlay(pageInfo: PdfPageInfo): ReactNode {
        const page: PageInfo = {
            number: pageInfo.number,
            width: pageInfo.width,
            height: pageInfo.height,
        };
        const pageFields = orderedFields.filter((field) => field.page === page.number);
        const previewType: FieldType = tool === "boolean" ? "boolean" : "text";
        const preview =
            drawing !== null && drawing.page === page.number
                ? draggedOrClickRect(drawing, previewType, page)
                : null;
        return (
            <div className="poph-doc-fields__page" data-page-number={page.number}>
                <div
                    className="poph-doc-fields__page-surface"
                    onClick={clearSelection}
                    aria-hidden="true"
                />
                {pageFields.map((field) => {
                    const rect =
                        interaction !== null && interaction.key === field.key
                            ? interaction.currentRect
                            : fieldRect(field);
                    return (
                        <FieldBox
                            key={field.key}
                            field={field}
                            label={labels[field.key] ?? field.label}
                            rect={rect}
                            page={page}
                            selected={state.selectedKey === field.key}
                            readOnly={readOnly}
                            locked={locked}
                            onSelect={(key) => {
                                if (tool !== "select") {
                                    stopActivePointer();
                                    setDrawing(null);
                                    setTool("select");
                                }
                                dispatch({ type: "select", key });
                            }}
                            onMoveStart={beginMove}
                            onResizeStart={beginResize}
                            onKeyDown={handleFieldKeyDown}
                        />
                    );
                })}
                {preview !== null ? (
                    <div
                        className="poph-doc-fields__draw-preview"
                        aria-hidden="true"
                        style={{
                            left: `${preview.x * 100}%`,
                            top: `${preview.y * 100}%`,
                            width: `${preview.w * 100}%`,
                            height: `${preview.h * 100}%`,
                        }}
                    />
                ) : null}
                {tool !== "select" && !readOnly && !locked ? (
                    <div
                        className="poph-doc-fields__draw-layer"
                        data-tool={tool}
                        onPointerDown={(event) => startDrawing(event, pageInfo)}
                    />
                ) : null}
            </div>
        );
    }

    function draggedOrClickRect(
        currentDrawing: DrawingState,
        type: FieldType,
        page: PageInfo,
    ): FractionRect {
        const raw = normalizeFractionRect({
            x: currentDrawing.start.x,
            y: currentDrawing.start.y,
            w: currentDrawing.current.x - currentDrawing.start.x,
            h: currentDrawing.current.y - currentDrawing.start.y,
        });
        return clampFractionRect(raw, MIN_FIELD_SIZE[type], page);
    }

    function unsupportedMessage(reason: UnsupportedReason): string {
        switch (reason) {
            case "encrypted":
                return t("documentFields.reasonEncrypted");
            case "damaged":
                return t("documentFields.reasonDamaged");
            case "not_pdf":
                return t("documentFields.reasonNotPdf");
            case "too_many_pages":
                return t("documentFields.reasonTooManyPages", { limit: MAX_DOCUMENT_PAGES });
        }
    }

    const canPreview = !readOnly && !isUnsupported && !loading && !locked;
    const canSave =
        !readOnly &&
        !isUnsupported &&
        !loading &&
        !locked &&
        saveState !== "conflict" &&
        onSave !== undefined;

    const usedByMessage =
        usedBy.length === 1
            ? t("documentFields.usedByOne")
            : t("documentFields.usedByMany", { count: usedBy.length });

    const documentKeyHandlerRef = useRef<(event: KeyboardEvent) => void>(() => {});
    documentKeyHandlerRef.current = handleDocumentKeyDown;

    useEffect(() => {
        if (!open) return;
        const listener = (event: KeyboardEvent) => documentKeyHandlerRef.current(event);
        document.addEventListener("keydown", listener);
        return () => document.removeEventListener("keydown", listener);
    }, [open]);

    return (
        <>
            <SofaModal
                open={open}
                onOpenChange={(nextOpen) => {
                    if (!nextOpen) requestClose();
                }}
                title={t("documentFields.title")}
                description={fileName}
                closeLabel={t("documentFields.close")}
                size="full"
                id="poph-document-fields"
                className="poph-doc-fields-modal"
            >
                <SofaToastRegion label={t("documentFields.toastRegion")} />
                <div
                    className="poph-doc-fields"
                    data-readonly={readOnly || undefined}
                    data-locked={locked || undefined}
                    data-tool={tool}
                >
                    <div className="poph-doc-fields__actions">
                        <div className="poph-doc-fields__meta">
                            {readOnly && (
                                <SofaTag tier="quiet">{t("documentFields.readOnly")}</SofaTag>
                            )}
                            {dirty && !readOnly && (
                                <span className="poph-doc-fields__dirty">
                                    {t("documentFields.unsavedChanges")}
                                </span>
                            )}
                            {locked && (
                                <span
                                    className="poph-doc-fields__saving"
                                    role="status"
                                    aria-live="polite"
                                >
                                    {t("documentFields.savingStatus")}
                                </span>
                            )}
                        </div>
                        {!readOnly && !isUnsupported && (
                            <div className="poph-doc-fields__actions-buttons">
                                <SofaButton
                                    variant="subtle"
                                    size="sm"
                                    disabled={!canPreview}
                                    onClick={handlePreview}
                                >
                                    {t("documentFields.preview")}
                                </SofaButton>
                                <SofaButton
                                    variant="primary"
                                    size="sm"
                                    loading={locked}
                                    disabled={!canSave}
                                    onClick={handleSave}
                                >
                                    {t("documentFields.save")}
                                </SofaButton>
                            </div>
                        )}
                    </div>
                    {saveState === "conflict" && (
                        <div className="poph-doc-fields__banner">
                            <SofaBanner
                                tone="danger"
                                title={t("documentFields.conflictTitle")}
                                action={
                                    <SofaButton
                                        variant="subtle"
                                        size="sm"
                                        onClick={() => onReload?.()}
                                    >
                                        {t("documentFields.reload")}
                                    </SofaButton>
                                }
                            />
                        </div>
                    )}
                    {saveState === "error" && (
                        <div className="poph-doc-fields__banner">
                            <SofaBanner
                                tone="danger"
                                title={t("documentFields.networkErrorTitle")}
                                action={
                                    <SofaButton
                                        variant="subtle"
                                        size="sm"
                                        onClick={handleRetry}
                                    >
                                        {t("documentFields.retry")}
                                    </SofaButton>
                                }
                            >
                                {saveError ?? t("documentFields.networkErrorBody")}
                            </SofaBanner>
                        </div>
                    )}
                    {usedBy.length > 0 && (
                        <div className="poph-doc-fields__banner">
                            <SofaBanner tone="warn">{usedByMessage}</SofaBanner>
                        </div>
                    )}
                    {signed && (
                        <div className="poph-doc-fields__banner">
                            <SofaBanner tone="warn">{t("documentFields.signedWarning")}</SofaBanner>
                        </div>
                    )}
                    {isUnsupported ? (
                        <div className="poph-doc-fields__unsupported">
                            <SofaErrorState
                                title={t("documentFields.unsupportedTitle")}
                                description={unsupportedMessage(unsupported)}
                            />
                        </div>
                    ) : (
                        <>
                            <EditorToolbar
                                tool={tool}
                                onToolChange={(nextTool) => {
                                    if (readOnly || locked || loading) return;
                                    stopActivePointer();
                                    setDrawing(null);
                                    setTool(nextTool);
                                }}
                                onUndo={performUndo}
                                onRedo={performRedo}
                                canUndo={state.past.length > 0}
                                canRedo={state.future.length > 0}
                                zoom={zoom}
                                onZoomIn={zoomIn}
                                onZoomOut={zoomOut}
                                onZoomFit={fitZoom}
                                currentPage={currentPage}
                                pageCount={pageCount}
                                onPreviousPage={() => goToPage(currentPage - 1)}
                                onNextPage={() => goToPage(currentPage + 1)}
                                readOnly={readOnly}
                                disabled={toolbarDisabled}
                                locked={locked}
                            />
                            <div className="poph-doc-fields__layout">
                                <div className="poph-doc-fields__stage" ref={stageRef}>
                                    {loading || source === undefined ? (
                                        <PageSkeleton
                                            label={t("documentFields.loadingDocument")}
                                        />
                                    ) : (
                                        <PdfPages
                                            ref={pdfRef}
                                            source={source}
                                            zoom={zoom}
                                            onDocument={handleDocument}
                                            onActivePageChange={handleActivePage}
                                            onError={handlePdfError}
                                            renderLoading={() => (
                                                <PageSkeleton
                                                    label={t(
                                                        "documentFields.loadingDocument",
                                                    )}
                                                />
                                            )}
                                            renderError={() => null}
                                            renderPageOverlay={renderPageOverlay}
                                            pageLabel={(pageNumber) =>
                                                t("documentFields.pageLabel", { page: pageNumber })
                                            }
                                            className="poph-doc-fields__pages"
                                        />
                                    )}
                                    {documentReady &&
                                        !loading &&
                                        orderedFields.length === 0 &&
                                        !readOnly && (
                                            <div className="poph-doc-fields__empty">
                                                <p>{t("documentFields.emptyInvite")}</p>
                                                <SofaButton
                                                    variant="primary"
                                                    size="sm"
                                                    disabled={locked}
                                                    onClick={() => createFieldAtCenter("text")}
                                                >
                                                    {t("documentFields.emptyAddText")}
                                                </SofaButton>
                                            </div>
                                        )}
                                    {documentReady &&
                                        !loading &&
                                        orderedFields.length === 0 &&
                                        readOnly && (
                                            <p className="poph-doc-fields__empty-readonly">
                                                {t("documentFields.emptyReadOnly")}
                                            </p>
                                        )}
                                </div>
                                <FieldsPanel
                                    fields={orderedFields}
                                    labels={labels}
                                    errors={labelErrors}
                                    selectedKey={state.selectedKey}
                                    overlapNames={overlapNames}
                                    readOnly={readOnly}
                                    locked={locked}
                                    loading={panelLoading}
                                    nameInputId={nameInputId}
                                    onSelect={selectFieldFromPanel}
                                    onRename={handleRename}
                                    onNameBlur={handleNameBlur}
                                    onChangeType={handleChangeType}
                                    onDelete={handleDeleteField}
                                />
                            </div>
                        </>
                    )}
                    <div
                        className="poph-doc-fields__announcer"
                        role="status"
                        aria-live="polite"
                        aria-atomic="true"
                    >
                        {announcement}
                    </div>
                </div>
            </SofaModal>
            <SofaConfirmDialog
                open={confirmDiscardOpen}
                onOpenChange={(nextOpen) => {
                    if (!nextOpen) setConfirmDiscardOpen(false);
                }}
                title={t("documentFields.discardTitle")}
                description={t("documentFields.discardDescription")}
                confirmLabel={t("documentFields.discardConfirm")}
                cancelLabel={t("documentFields.discardCancel")}
                closeLabel={t("documentFields.discardClose")}
                tone="danger"
                onConfirm={() => {
                    setConfirmDiscardOpen(false);
                    onClose?.();
                }}
            />
        </>
    );
}
