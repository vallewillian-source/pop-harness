import { useEffect, useRef, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import type { Translator } from "../i18n";
import { Icon } from "./icons";

const TITLE_ID = "local-stop-dialog-title";
const BODY_ID = "local-stop-dialog-body";

export function StopServerDialog({
    t,
    busy,
    failed,
    onCancel,
    onConfirm,
    returnFocusRef,
}: {
    t: Translator;
    busy: boolean;
    failed: boolean;
    onCancel: () => void;
    onConfirm: () => void;
    returnFocusRef?: RefObject<HTMLElement | null>;
}): ReactNode {
    const dialogRef = useRef<HTMLDivElement | null>(null);
    const cancelRef = useRef<HTMLButtonElement | null>(null);
    const confirmRef = useRef<HTMLButtonElement | null>(null);
    const restoreRef = useRef<HTMLElement | null>(null);
    const returnRef = useRef(returnFocusRef);
    returnRef.current = returnFocusRef;

    useEffect(() => {
        const active = document.activeElement;
        restoreRef.current = active instanceof HTMLElement ? active : null;
        confirmRef.current?.focus();
        return () => {
            const target = returnRef.current?.current ?? restoreRef.current;
            if (target !== null && target.isConnected) {
                target.focus();
            }
        };
    }, []);

    useEffect(() => {
        function onKeyDown(event: globalThis.KeyboardEvent): void {
            if (event.key !== "Escape" || event.defaultPrevented) {
                return;
            }
            event.preventDefault();
            if (!busy) {
                onCancel();
            }
        }
        document.addEventListener("keydown", onKeyDown);
        return () => {
            document.removeEventListener("keydown", onKeyDown);
        };
    }, [busy, onCancel]);

    function handleKeyDown(event: KeyboardEvent<HTMLDivElement>): void {
        if (event.key !== "Tab") {
            return;
        }
        const focusable = [cancelRef.current, confirmRef.current].filter(
            (item): item is HTMLButtonElement => item !== null && !item.disabled,
        );
        if (focusable.length === 0) {
            return;
        }
        const first = focusable[0];
        const last = focusable[focusable.length - 1];
        if (first === undefined || last === undefined) {
            return;
        }
        if (event.shiftKey && document.activeElement === first) {
            event.preventDefault();
            last.focus();
            return;
        }
        if (!event.shiftKey && document.activeElement === last) {
            event.preventDefault();
            first.focus();
        }
    }

    return (
        <div
            className="local-dialog-backdrop"
            onMouseDown={(event) => {
                if (event.target === event.currentTarget && !busy) {
                    onCancel();
                }
            }}
        >
            <div
                ref={dialogRef}
                className="local-dialog"
                role="dialog"
                aria-modal="true"
                aria-labelledby={TITLE_ID}
                aria-describedby={BODY_ID}
                onKeyDown={handleKeyDown}
            >
                <span className="local-dialog__tile" aria-hidden="true">
                    <Icon name="power" size={20} strokeWidth={1.8} />
                </span>
                <h2 id={TITLE_ID} className="local-dialog__title">
                    {t("stopDialog.title")}
                </h2>
                <p id={BODY_ID} className="local-dialog__body">
                    {t("stopDialog.body")}
                </p>
                {failed && (
                    <p className="local-dialog__error" role="alert">
                        <Icon name="alert" size={14} />
                        <span>{t("common.actionFailed")}</span>
                    </p>
                )}
                <div className="local-dialog__footer">
                    <button
                        ref={cancelRef}
                        type="button"
                        className="local-button local-button--secondary local-button--dialog"
                        onClick={onCancel}
                        disabled={busy}
                    >
                        {t("stopDialog.cancel")}
                    </button>
                    <button
                        ref={confirmRef}
                        type="button"
                        className="local-button local-button--primary local-button--dialog"
                        onClick={onConfirm}
                        disabled={busy}
                    >
                        {t("stopDialog.confirm")}
                    </button>
                </div>
            </div>
        </div>
    );
}
