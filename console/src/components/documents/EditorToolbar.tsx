import {
    IconChevronLeft,
    IconChevronRight,
    IconMinus,
    IconPlus,
    SofaButton,
    SofaIconButton,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { MAX_ZOOM, MIN_ZOOM } from "./geometry";

export type EditorTool = "select" | "text" | "boolean";

export type EditorToolbarProps = {
    tool: EditorTool;
    onToolChange: (tool: EditorTool) => void;
    onUndo: () => void;
    onRedo: () => void;
    canUndo: boolean;
    canRedo: boolean;
    zoom: number;
    onZoomIn: () => void;
    onZoomOut: () => void;
    onZoomFit: () => void;
    currentPage: number;
    pageCount: number;
    onPreviousPage: () => void;
    onNextPage: () => void;
    readOnly?: boolean;
    disabled?: boolean;
    locked?: boolean;
};

export function EditorToolbar({
    tool,
    onToolChange,
    onUndo,
    onRedo,
    canUndo,
    canRedo,
    zoom,
    onZoomIn,
    onZoomOut,
    onZoomFit,
    currentPage,
    pageCount,
    onPreviousPage,
    onNextPage,
    readOnly = false,
    disabled = false,
    locked = false,
}: EditorToolbarProps) {
    const { translate: t } = useI18n();
    const editingDisabled = disabled || locked;
    const zoomPercent = Math.round(zoom * 100);

    return (
        <div
            className="poph-doc-fields__toolbar"
            role="toolbar"
            aria-label={t("documentFields.toolbarLabel")}
        >
            {!readOnly && (
                <>
                    <div
                        className="poph-doc-fields__toolbar-group"
                        role="group"
                        aria-label={t("documentFields.toolsLabel")}
                    >
                        <SofaButton
                            variant={tool === "select" ? "secondary" : "subtle"}
                            size="sm"
                            className="poph-doc-fields__tool"
                            aria-pressed={tool === "select"}
                            disabled={editingDisabled}
                            onClick={() => onToolChange("select")}
                        >
                            {t("documentFields.select")}
                        </SofaButton>
                        <SofaButton
                            variant={tool === "text" ? "secondary" : "subtle"}
                            size="sm"
                            className="poph-doc-fields__tool"
                            aria-pressed={tool === "text"}
                            aria-keyshortcuts="T"
                            disabled={editingDisabled}
                            onClick={() => onToolChange("text")}
                        >
                            {t("documentFields.text")}
                        </SofaButton>
                        <SofaButton
                            variant={tool === "boolean" ? "secondary" : "subtle"}
                            size="sm"
                            className="poph-doc-fields__tool"
                            aria-pressed={tool === "boolean"}
                            aria-keyshortcuts="M"
                            disabled={editingDisabled}
                            onClick={() => onToolChange("boolean")}
                        >
                            {t("documentFields.mark")}
                        </SofaButton>
                    </div>
                    <div className="poph-doc-fields__toolbar-group">
                        <SofaButton
                            variant="subtle"
                            size="sm"
                            aria-keyshortcuts="Control+Z"
                            title={`${t("documentFields.undo")} (Ctrl+Z)`}
                            disabled={editingDisabled || !canUndo}
                            onClick={onUndo}
                        >
                            {t("documentFields.undo")}
                        </SofaButton>
                        <SofaButton
                            variant="subtle"
                            size="sm"
                            aria-keyshortcuts="Control+Shift+Z"
                            title={`${t("documentFields.redo")} (Ctrl+Shift+Z)`}
                            disabled={editingDisabled || !canRedo}
                            onClick={onRedo}
                        >
                            {t("documentFields.redo")}
                        </SofaButton>
                    </div>
                </>
            )}
            <div
                className="poph-doc-fields__toolbar-group poph-doc-fields__toolbar-group--zoom"
                role="group"
                aria-label={t("documentFields.zoomLabel")}
            >
                <SofaIconButton
                    label={t("documentFields.zoomOut")}
                    size={32}
                    disabled={disabled || zoom <= MIN_ZOOM}
                    onClick={onZoomOut}
                >
                    <IconMinus size={16} aria-hidden="true" />
                </SofaIconButton>
                <span className="poph-doc-fields__zoom-value" aria-live="polite">
                    {zoomPercent}%
                </span>
                <SofaIconButton
                    label={t("documentFields.zoomIn")}
                    size={32}
                    disabled={disabled || zoom >= MAX_ZOOM}
                    onClick={onZoomIn}
                >
                    <IconPlus size={16} aria-hidden="true" />
                </SofaIconButton>
                <SofaButton
                    variant="subtle"
                    size="sm"
                    disabled={disabled}
                    onClick={onZoomFit}
                >
                    {t("documentFields.fit")}
                </SofaButton>
            </div>
            <div
                className="poph-doc-fields__toolbar-group poph-doc-fields__toolbar-group--pages"
                role="group"
                aria-label={t("documentFields.pageNavLabel")}
            >
                <SofaIconButton
                    label={t("documentFields.previousPage")}
                    size={32}
                    disabled={disabled || currentPage <= 1}
                    onClick={onPreviousPage}
                >
                    <IconChevronLeft size={16} aria-hidden="true" />
                </SofaIconButton>
                <span className="poph-doc-fields__page-value">
                    {t("documentFields.pageOf", { current: currentPage, total: pageCount })}
                </span>
                <SofaIconButton
                    label={t("documentFields.nextPage")}
                    size={32}
                    disabled={disabled || pageCount === 0 || currentPage >= pageCount}
                    onClick={onNextPage}
                >
                    <IconChevronRight size={16} aria-hidden="true" />
                </SofaIconButton>
            </div>
        </div>
    );
}
