import { useEffect, useRef } from "react";
import { createPortal } from "react-dom";
import { SofaIcon } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";

const FOCUSABLE_SELECTOR =
    'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

type TriggerRef = { readonly current: HTMLElement | null };

let activeClose: (() => void) | null = null;
let bodyLockDepth = 0;
let previousBodyOverflow = "";

export function closeActiveImagePreview(): void {
    activeClose?.();
}

function lockBodyScroll(): () => void {
    if (bodyLockDepth === 0) {
        previousBodyOverflow = document.body.style.overflow;
        document.body.style.overflow = "hidden";
    }
    bodyLockDepth += 1;
    let released = false;
    return () => {
        if (released) return;
        released = true;
        bodyLockDepth = Math.max(0, bodyLockDepth - 1);
        if (bodyLockDepth === 0) {
            document.body.style.overflow = previousBodyOverflow;
        }
    };
}

function focusableWithin(root: HTMLElement): HTMLElement[] {
    return Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
        (element) => element.getAttribute("aria-hidden") !== "true",
    );
}

function IconClose({ size = 18 }: { size?: number }) {
    return (
        <SofaIcon size={size} aria-hidden="true">
            <path d="M6 6l12 12M18 6 6 18" />
        </SofaIcon>
    );
}

export type ImagePreviewDialogProps = {
    open: boolean;
    src: string;
    alt: string;
    name: string;
    triggerRef?: TriggerRef;
    onClose: () => void;
};

export function ImagePreviewDialog({
    open,
    src,
    alt,
    name,
    triggerRef,
    onClose,
}: ImagePreviewDialogProps) {
    const { translate: t } = useI18n();
    const panelRef = useRef<HTMLDivElement | null>(null);
    const closeRef = useRef<HTMLButtonElement | null>(null);
    const onCloseRef = useRef(onClose);
    onCloseRef.current = onClose;

    useEffect(() => {
        if (!open) return;
        const close = () => {
            onCloseRef.current();
        };
        if (activeClose !== null && activeClose !== close) activeClose();
        activeClose = close;

        const onKeyDown = (event: KeyboardEvent) => {
            if (activeClose !== close) return;
            if (event.key === "Escape") {
                event.preventDefault();
                event.stopPropagation();
                close();
                return;
            }
            if (event.key !== "Tab") return;
            const panel = panelRef.current;
            if (panel === null) return;
            const focusable = focusableWithin(panel);
            const first = focusable[0];
            const last = focusable[focusable.length - 1];
            if (first === undefined || last === undefined) {
                event.preventDefault();
                panel.focus();
                return;
            }
            const current = document.activeElement;
            if (!panel.contains(current)) {
                event.preventDefault();
                (event.shiftKey ? last : first).focus();
                return;
            }
            if (event.shiftKey && current === first) {
                event.preventDefault();
                last.focus();
                return;
            }
            if (!event.shiftKey && current === last) {
                event.preventDefault();
                first.focus();
            }
        };

        const onFocusIn = (event: FocusEvent) => {
            if (activeClose !== close) return;
            const panel = panelRef.current;
            const closeButton = closeRef.current;
            if (panel === null || closeButton === null) return;
            const target = event.target;
            if (target === closeButton) return;
            if (target instanceof Node && panel.contains(target)) return;
            if (document.activeElement === closeButton) return;
            closeButton.focus();
        };

        document.addEventListener("keydown", onKeyDown, true);
        document.addEventListener("focusin", onFocusIn, true);
        const unlock = lockBodyScroll();
        closeRef.current?.focus();
        return () => {
            document.removeEventListener("keydown", onKeyDown, true);
            document.removeEventListener("focusin", onFocusIn, true);
            if (activeClose === close) activeClose = null;
            unlock();
            const trigger = triggerRef?.current;
            if (trigger !== null && trigger !== undefined && trigger.isConnected) {
                trigger.focus();
            }
        };
    }, [open, triggerRef]);

    if (!open) return null;

    return createPortal(
        <div
            className="poph-image-preview"
            onClick={(event) => {
                if (event.target === event.currentTarget) onClose();
            }}
        >
            <div
                ref={panelRef}
                className="poph-image-preview__panel"
                role="dialog"
                aria-modal="true"
                aria-label={t("conversation.files.imagePreviewDialog", { name })}
                tabIndex={-1}
                onMouseDown={(event) => {
                    if (
                        event.target instanceof Node &&
                        closeRef.current?.contains(event.target) !== true
                    ) {
                        event.preventDefault();
                    }
                }}
            >
                <header className="poph-image-preview__header">
                    <h2 className="poph-image-preview__name" title={name}>
                        {name}
                    </h2>
                    <button
                        ref={closeRef}
                        type="button"
                        className="poph-image-preview__close"
                        aria-label={t("conversation.files.imagePreviewClose", { name })}
                        onClick={onClose}
                    >
                        <IconClose />
                    </button>
                </header>
                <div className="poph-image-preview__stage">
                    <img className="poph-image-preview__image" src={src} alt={alt} />
                </div>
            </div>
        </div>,
        document.body,
    );
}
