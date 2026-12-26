import { useCallback, useEffect, useRef, useState } from "react";
import type { RefObject } from "react";
import { useI18n } from "../../../i18n";

export const MESSAGE_JUMP_HIGHLIGHT_MS = 1600;
export const MESSAGE_JUMP_NOTICE_MS = 2600;
export const MESSAGE_JUMP_CLASS = "poph-conv-msg--jump";

export type MessageJumpTarget = {
    message_id: string | null;
    state?: string | null;
};

function prefersReducedMotion(): boolean {
    try {
        return (
            typeof globalThis.matchMedia === "function" &&
            globalThis.matchMedia("(prefers-reduced-motion: reduce)").matches
        );
    } catch {
        return false;
    }
}

function noticeKeyFor(state: string | null | undefined): string {
    switch (state) {
        case "other_conversation":
            return "conversation.reply.otherConversation";
        case "other_chat":
            return "conversation.reply.otherChat";
        default:
            return "conversation.reply.missing";
    }
}

function findMessageElement(
    scroller: HTMLElement | null,
    messageId: string,
): HTMLElement | null {
    if (messageId === "") return null;
    const root: ParentNode = scroller ?? document;
    const elements = root.querySelectorAll<HTMLElement>("[data-message-id]");
    for (const element of elements) {
        if (element.dataset.messageId === messageId) return element;
    }
    return null;
}

export type MessageJumpState = {
    jumpTo: (target: MessageJumpTarget) => void;
    notice: string | null;
    clearNotice: () => void;
    activeRef: RefObject<boolean>;
};

export function useMessageJump(
    scrollerRef: RefObject<HTMLElement | null>,
): MessageJumpState {
    const { translate: t } = useI18n();
    const [notice, setNotice] = useState<string | null>(null);
    const activeRef = useRef(false);
    const highlightedRef = useRef<HTMLElement | null>(null);
    const highlightTimer = useRef<number | undefined>(undefined);
    const noticeTimer = useRef<number | undefined>(undefined);

    const clearHighlight = useCallback(() => {
        if (highlightTimer.current !== undefined) {
            globalThis.clearTimeout(highlightTimer.current);
            highlightTimer.current = undefined;
        }
        highlightedRef.current?.classList.remove(MESSAGE_JUMP_CLASS);
        highlightedRef.current = null;
        activeRef.current = false;
    }, []);

    const clearNotice = useCallback(() => {
        if (noticeTimer.current !== undefined) {
            globalThis.clearTimeout(noticeTimer.current);
            noticeTimer.current = undefined;
        }
        setNotice(null);
    }, []);

    const showNotice = useCallback(
        (key: string) => {
            if (noticeTimer.current !== undefined) {
                globalThis.clearTimeout(noticeTimer.current);
            }
            setNotice(t(key as Parameters<typeof t>[0]));
            noticeTimer.current = globalThis.setTimeout(() => {
                noticeTimer.current = undefined;
                setNotice(null);
            }, MESSAGE_JUMP_NOTICE_MS);
        },
        [t],
    );

    const jumpTo = useCallback(
        (target: MessageJumpTarget) => {
            const messageId = target.message_id?.trim() ?? "";
            const element =
                messageId === "" ? null : findMessageElement(scrollerRef.current, messageId);
            if (element === null) {
                showNotice(noticeKeyFor(target.state));
                return;
            }
            clearNotice();
            clearHighlight();
            activeRef.current = true;
            if (!element.hasAttribute("tabindex")) {
                element.setAttribute("tabindex", "-1");
            }
            const reduced = prefersReducedMotion();
            element.scrollIntoView?.({
                block: "center",
                behavior: reduced ? "auto" : "smooth",
            });
            element.focus?.({ preventScroll: true });
            element.classList.add(MESSAGE_JUMP_CLASS);
            highlightedRef.current = element;
            highlightTimer.current = globalThis.setTimeout(() => {
                highlightTimer.current = undefined;
                if (highlightedRef.current === element) {
                    element.classList.remove(MESSAGE_JUMP_CLASS);
                    highlightedRef.current = null;
                }
                activeRef.current = false;
            }, MESSAGE_JUMP_HIGHLIGHT_MS);
        },
        [clearHighlight, clearNotice, scrollerRef, showNotice],
    );

    useEffect(() => {
        return () => {
            if (highlightTimer.current !== undefined) {
                globalThis.clearTimeout(highlightTimer.current);
            }
            if (noticeTimer.current !== undefined) {
                globalThis.clearTimeout(noticeTimer.current);
            }
            highlightedRef.current?.classList.remove(MESSAGE_JUMP_CLASS);
            highlightedRef.current = null;
            activeRef.current = false;
        };
    }, []);

    return { jumpTo, notice, clearNotice, activeRef };
}
