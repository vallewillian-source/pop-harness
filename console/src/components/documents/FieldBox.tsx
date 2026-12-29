import type { KeyboardEvent, PointerEvent } from "react";
import type { FractionRect, ResizeHandle } from "./geometry";
import type { DocumentField, PageInfo } from "./fieldState";
import { useI18n } from "../../i18n";

const HANDLES: readonly ResizeHandle[] = [
    "nw",
    "n",
    "ne",
    "e",
    "se",
    "s",
    "sw",
    "w",
];

export type FieldBoxProps = {
    field: DocumentField;
    label: string;
    rect: FractionRect;
    page: PageInfo;
    selected: boolean;
    readOnly: boolean;
    locked: boolean;
    onSelect: (key: string) => void;
    onMoveStart: (
        event: PointerEvent<HTMLDivElement>,
        field: DocumentField,
        rect: FractionRect,
        page: PageInfo,
    ) => void;
    onResizeStart: (
        event: PointerEvent<HTMLSpanElement>,
        field: DocumentField,
        rect: FractionRect,
        handle: ResizeHandle,
        page: PageInfo,
    ) => void;
    onKeyDown: (event: KeyboardEvent<HTMLDivElement>, field: DocumentField) => void;
};

export function FieldBox({
    field,
    label,
    rect,
    page,
    selected,
    readOnly,
    locked,
    onSelect,
    onMoveStart,
    onResizeStart,
    onKeyDown,
}: FieldBoxProps) {
    const { translate: t } = useI18n();
    const displayLabel = label.trim() === "" ? t("documentFields.unnamedField") : label;
    const typeLabel =
        field.type === "text" ? t("documentFields.typeText") : t("documentFields.typeMark");
    const className = [
        "poph-doc-fields__field",
        `poph-doc-fields__field--${field.type}`,
        selected ? "poph-doc-fields__field--selected" : "",
        rect.y < 0.07 ? "poph-doc-fields__field--label-below" : "",
    ]
        .filter(Boolean)
        .join(" ");

    function handlePointerDown(event: PointerEvent<HTMLDivElement>) {
        if (event.button !== 0 && event.button !== undefined) return;
        onSelect(field.key);
        if (readOnly || locked) return;
        onMoveStart(event, field, rect, page);
    }

    function handleHandleDown(event: PointerEvent<HTMLSpanElement>, handle: ResizeHandle) {
        event.stopPropagation();
        event.preventDefault();
        if (readOnly || locked) return;
        onSelect(field.key);
        onResizeStart(event, field, rect, handle, page);
    }

    return (
        <div
            className={className}
            role="button"
            tabIndex={0}
            aria-label={t("documentFields.fieldAriaLabel", {
                name: displayLabel,
                type: typeLabel,
                page: field.page,
            })}
            aria-pressed={selected}
            aria-disabled={locked || undefined}
            data-field-key={field.key}
            data-field-type={field.type}
            style={{
                left: `${rect.x * 100}%`,
                top: `${rect.y * 100}%`,
                width: `${rect.w * 100}%`,
                height: `${rect.h * 100}%`,
            }}
            onPointerDown={handlePointerDown}
            onFocus={() => onSelect(field.key)}
            onKeyDown={(event) => onKeyDown(event, field)}
        >
            <span className="poph-doc-fields__field-label" aria-hidden="true">
                {displayLabel}
            </span>
            {selected && !readOnly && !locked
                ? HANDLES.map((handle) => (
                      <span
                          key={handle}
                          className={`poph-doc-fields__handle poph-doc-fields__handle--${handle}`}
                          data-handle={handle}
                          aria-hidden="true"
                          onPointerDown={(event) => handleHandleDown(event, handle)}
                      />
                  ))
                : null}
        </div>
    );
}
