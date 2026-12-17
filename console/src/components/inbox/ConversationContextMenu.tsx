import {
    useCallback,
    useEffect,
    useLayoutEffect,
    useRef,
    useState,
    type CSSProperties,
    type KeyboardEvent,
} from "react";
import { createPortal } from "react-dom";
import { useI18n } from "../../i18n";
import type { ConversationMenuAction, ConversationMenuActionId } from "./conversationMenu";

export type ConversationContextMenuProps = {
    open: boolean;
    x: number;
    y: number;
    label: string;
    actions: ConversationMenuAction[];
    returnFocusTo: HTMLElement | null;
    onAction: (id: ConversationMenuActionId) => void;
    onClose: () => void;
};

const GUTTER = 8;

type Point = { left: number; top: number };

function clampPoint(
    x: number,
    y: number,
    width: number,
    height: number,
    viewportWidth: number,
    viewportHeight: number,
): Point {
    const maxLeft = Math.max(GUTTER, viewportWidth - width - GUTTER);
    const maxTop = Math.max(GUTTER, viewportHeight - height - GUTTER);
    return {
        left: Math.min(Math.max(x, GUTTER), maxLeft),
        top: Math.min(Math.max(y, GUTTER), maxTop),
    };
}

export function ConversationContextMenu({
    open,
    x,
    y,
    label,
    actions,
    returnFocusTo,
    onAction,
    onClose,
}: ConversationContextMenuProps) {
    const { translate: t } = useI18n();
    const menuRef = useRef<HTMLDivElement | null>(null);
    const [point, setPoint] = useState<Point | null>(null);
    const closeRef = useRef(onClose);
    closeRef.current = onClose;
    const returnRef = useRef(returnFocusTo);
    returnRef.current = returnFocusTo;

    const close = useCallback(() => {
        closeRef.current();
        const target = returnRef.current;
        if (target !== null && target.isConnected) {
            const link = target.querySelector<HTMLElement>("a");
            (link ?? target).focus();
        }
    }, []);

    useLayoutEffect(() => {
        if (!open) return;
        const menu = menuRef.current;
        if (menu === null) return;
        setPoint(
            clampPoint(
                x,
                y,
                menu.offsetWidth,
                menu.offsetHeight,
                window.innerWidth,
                window.innerHeight,
            ),
        );
    }, [open, x, y]);

    useEffect(() => {
        if (!open || point === null) return;
        menuRef.current
            ?.querySelector<HTMLButtonElement>('[role="menuitem"]')
            ?.focus({ preventScroll: true });
    }, [open, point]);

    useEffect(() => {
        if (!open) return;
        const onPointerDown = (event: PointerEvent) => {
            const target = event.target as Node | null;
            if (target !== null && menuRef.current?.contains(target)) return;
            close();
        };
        const onKeyDown = (event: KeyboardEvent | globalThis.KeyboardEvent) => {
            if (event.key === "Escape") close();
        };
        const onContextMenu = (event: globalThis.MouseEvent) => {
            if (event.defaultPrevented) return;
            const target = event.target as Node | null;
            if (target !== null && menuRef.current?.contains(target)) return;
            close();
        };
        const onScrollOrResize = () => close();
        document.addEventListener("pointerdown", onPointerDown);
        document.addEventListener("keydown", onKeyDown);
        document.addEventListener("contextmenu", onContextMenu);
        window.addEventListener("resize", onScrollOrResize);
        window.addEventListener("scroll", onScrollOrResize, true);
        return () => {
            document.removeEventListener("pointerdown", onPointerDown);
            document.removeEventListener("keydown", onKeyDown);
            document.removeEventListener("contextmenu", onContextMenu);
            window.removeEventListener("resize", onScrollOrResize);
            window.removeEventListener("scroll", onScrollOrResize, true);
        };
    }, [open, close]);

    if (!open || actions.length === 0) return null;

    const onItemKeyDown = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
        const items = Array.from(
            menuRef.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]') ?? [],
        );
        if (items.length === 0) return;
        let next: number | null = null;
        switch (event.key) {
            case "ArrowDown":
                next = Math.min(index + 1, items.length - 1);
                break;
            case "ArrowUp":
                next = Math.max(index - 1, 0);
                break;
            case "Home":
                next = 0;
                break;
            case "End":
                next = items.length - 1;
                break;
            case "Tab":
                close();
                return;
            default:
                return;
        }
        event.preventDefault();
        items[next ?? index]?.focus({ preventScroll: true });
    };

    const style: CSSProperties =
        point === null
            ? { visibility: "hidden", top: GUTTER, left: GUTTER }
            : { top: point.top, left: point.left };

    return createPortal(
        <div
            ref={menuRef}
            className="poph-conv-menu"
            role="menu"
            aria-label={label}
            style={style}
            onContextMenu={(event) => event.preventDefault()}
        >
            {actions.map((action, index) => (
                <button
                    key={action.id}
                    type="button"
                    role="menuitem"
                    className={
                        action.danger === true
                            ? "poph-conv-menu__item poph-conv-menu__item--danger"
                            : "poph-conv-menu__item"
                    }
                    onClick={() => {
                        onAction(action.id);
                        closeRef.current();
                    }}
                    onKeyDown={(event) => onItemKeyDown(event, index)}
                >
                    {t(action.labelKey)}
                </button>
            ))}
        </div>,
        document.body,
    );
}
