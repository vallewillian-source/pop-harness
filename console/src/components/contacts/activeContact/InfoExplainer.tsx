import {
    useCallback,
    useEffect,
    useId,
    useLayoutEffect,
    useRef,
    useState,
    type CSSProperties,
} from "react";
import { createPortal } from "react-dom";
import { IconInfo } from "@sofacoding/sofa-ui";
import "../../../styles/info-popover.css";

export type InfoExplainerProps = {
    readonly label: string;
    readonly text: string;
    readonly secondary?: string;
};

const CLOSE_DELAY_MS = 140;
const VIEWPORT_GUTTER = 12;
const ANCHOR_GAP = 10;

type Placement = {
    readonly top: number;
    readonly left: number;
    readonly arrow: number;
    readonly side: "below" | "above";
};

export function InfoExplainer({ label, text, secondary }: InfoExplainerProps) {
    const popoverId = useId();
    const triggerRef = useRef<HTMLButtonElement>(null);
    const popoverRef = useRef<HTMLDivElement>(null);
    const closeTimer = useRef<number | undefined>(undefined);
    const skipFocusOpen = useRef(false);
    const [open, setOpen] = useState(false);
    const [pinned, setPinned] = useState(false);
    const [placement, setPlacement] = useState<Placement | null>(null);

    const cancelClose = useCallback(() => {
        window.clearTimeout(closeTimer.current);
    }, []);

    const show = useCallback(() => {
        cancelClose();
        setOpen(true);
    }, [cancelClose]);

    const hide = useCallback(() => {
        cancelClose();
        setOpen(false);
        setPinned(false);
        setPlacement(null);
    }, [cancelClose]);

    const hideSoon = useCallback(() => {
        cancelClose();
        closeTimer.current = window.setTimeout(hide, CLOSE_DELAY_MS);
    }, [cancelClose, hide]);

    useEffect(() => cancelClose, [cancelClose]);

    useLayoutEffect(() => {
        if (!open) return;
        const trigger = triggerRef.current;
        const popover = popoverRef.current;
        if (trigger === null || popover === null) return;
        const anchor = trigger.getBoundingClientRect();
        const width = popover.offsetWidth;
        const height = popover.offsetHeight;
        const center = anchor.left + anchor.width / 2;
        const maxLeft = Math.max(VIEWPORT_GUTTER, window.innerWidth - width - VIEWPORT_GUTTER);
        const left = Math.min(Math.max(center - width / 2, VIEWPORT_GUTTER), maxLeft);
        const fitsBelow =
            anchor.bottom + ANCHOR_GAP + height + VIEWPORT_GUTTER <= window.innerHeight;
        const side = fitsBelow || anchor.top < height + ANCHOR_GAP ? "below" : "above";
        setPlacement({
            left,
            top: side === "below" ? anchor.bottom + ANCHOR_GAP : anchor.top - ANCHOR_GAP - height,
            arrow: center - left,
            side,
        });
    }, [open]);

    useEffect(() => {
        if (!open) return;
        const onKey = (event: KeyboardEvent) => {
            if (event.key !== "Escape") return;
            event.preventDefault();
            event.stopPropagation();
            hide();
            skipFocusOpen.current = true;
            triggerRef.current?.focus();
            skipFocusOpen.current = false;
        };
        const onPointer = (event: PointerEvent) => {
            const target = event.target as Node;
            if (triggerRef.current?.contains(target) || popoverRef.current?.contains(target)) {
                return;
            }
            hide();
        };
        document.addEventListener("keydown", onKey, true);
        document.addEventListener("pointerdown", onPointer);
        window.addEventListener("resize", hide);
        window.addEventListener("scroll", hide, true);
        return () => {
            document.removeEventListener("keydown", onKey, true);
            document.removeEventListener("pointerdown", onPointer);
            window.removeEventListener("resize", hide);
            window.removeEventListener("scroll", hide, true);
        };
    }, [open, hide]);

    const style: CSSProperties =
        placement === null
            ? { visibility: "hidden", top: 0, left: 0 }
            : {
                  top: placement.top,
                  left: placement.left,
                  ["--poph-info-arrow" as string]: `${placement.arrow}px`,
              };
    const portalRoot =
        typeof document === "undefined"
            ? null
            : (triggerRef.current?.closest<HTMLElement>(".sofa-modal") ?? document.body);

    return (
        <>
            <button
                ref={triggerRef}
                type="button"
                className="poph-info-trigger poph-ac__info-trigger"
                aria-label={label}
                aria-expanded={open}
                aria-controls={open ? popoverId : undefined}
                data-open={open || undefined}
                onMouseEnter={show}
                onMouseLeave={() => {
                    if (!pinned) hideSoon();
                }}
                onFocus={() => {
                    if (!skipFocusOpen.current) show();
                }}
                onBlur={(event) => {
                    if (!popoverRef.current?.contains(event.relatedTarget as Node | null)) {
                        hide();
                    }
                }}
                onClick={() => {
                    if (open && pinned) {
                        hide();
                    } else {
                        show();
                        setPinned(true);
                    }
                }}
            >
                <IconInfo size={16} strokeWidth={1.5} aria-hidden="true" />
            </button>
            {open &&
                portalRoot !== null &&
                createPortal(
                    <div
                        ref={popoverRef}
                        id={popoverId}
                        role="tooltip"
                        className="poph-info-popover poph-ac__explainer"
                        data-side={placement?.side ?? "below"}
                        style={style}
                        onMouseEnter={cancelClose}
                        onMouseLeave={() => {
                            if (!pinned) hideSoon();
                        }}
                    >
                        <span className="poph-info-popover__arrow" aria-hidden="true" />
                        <p className="poph-info-popover__description">{text}</p>
                        {secondary !== undefined && (
                            <p className="poph-info-popover__description poph-ac__explainer-secondary">
                                {secondary}
                            </p>
                        )}
                    </div>,
                    portalRoot,
                )}
        </>
    );
}
