import { useCallback, useEffect, useId, useRef, useState } from "react";
import { useLocation } from "react-router-dom";
import { SofaButton, SofaIcon, type SofaIconProps } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { useNotificationState } from "../../notifications/useNotificationState";
import {
    shouldOfferNotificationPrompt,
    snoozeNotificationPrompt,
} from "../../notifications/preferences";
import { useSession } from "../../session/Session";
import { useIsMobile } from "../inbox/responsive";
import { NOTIFICATION_PREFERENCE_EVENT } from "./NotificationGuidance";
import "../../styles/notifications.css";

export type NotificationPromptProps = {
    orgId: string;
    variant?: "card" | "strip";
};

export function NotificationBellIcon(props: SofaIconProps) {
    return (
        <SofaIcon {...props}>
            <path d="M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9" />
            <path d="M10.3 21a1.94 1.94 0 0 0 3.4 0" />
        </SofaIcon>
    );
}

function onInboxRoute(orgId: string, pathname: string): boolean {
    const parts = pathname.split("/").filter(Boolean);
    if (parts[0] !== "orgs" || parts.length < 3) return false;
    let org = parts[1] ?? "";
    try {
        org = decodeURIComponent(org);
    } catch {
        return false;
    }
    return org === orgId && parts[2] === "inbox";
}

function currentFocusElement(): HTMLElement | null {
    if (typeof document === "undefined") return null;
    const active = document.activeElement;
    return active instanceof HTMLElement && active !== document.body ? active : null;
}

export function NotificationPrompt({ orgId, variant = "card" }: NotificationPromptProps) {
    const { session, booting } = useSession();
    const { pathname } = useLocation();
    const mobile = useIsMobile();
    const ready = booting !== true && session !== null && session !== undefined;
    if (!ready || orgId === "" || !onInboxRoute(orgId, pathname)) return null;
    if (variant === "card" && mobile) return null;
    return <NotificationPromptContent orgId={orgId} variant={variant} />;
}

function NotificationPromptContent({
    orgId,
    variant,
}: {
    orgId: string;
    variant: "card" | "strip";
}) {
    const { translate: t } = useI18n();
    const { state, permission, enable } = useNotificationState(orgId);
    const [dismissed, setDismissed] = useState(false);
    const [pending, setPending] = useState(false);
    const [, setTick] = useState(0);
    const containerRef = useRef<HTMLDivElement>(null);
    const previousFocusRef = useRef<HTMLElement | null>(null);
    const focusInsideRef = useRef(false);
    const restoreOnCloseRef = useRef(false);
    const wasVisibleRef = useRef(false);
    const titleId = useId();

    useEffect(() => {
        setDismissed(false);
        setPending(false);
    }, [orgId]);

    useEffect(() => {
        const bump = () => setTick((value) => value + 1);
        window.addEventListener(NOTIFICATION_PREFERENCE_EVENT, bump);
        window.addEventListener("storage", bump);
        return () => {
            window.removeEventListener(NOTIFICATION_PREFERENCE_EVENT, bump);
            window.removeEventListener("storage", bump);
        };
    }, []);

    const offered = shouldOfferNotificationPrompt(orgId, permission, Date.now(), undefined);
    const visible =
        !dismissed && offered && state !== "insecure" && state !== "unsupported";

    useEffect(() => {
        if (!visible) return;
        focusInsideRef.current = false;
        restoreOnCloseRef.current = false;
        const active = currentFocusElement();
        if (active !== null && containerRef.current?.contains(active) !== true) {
            previousFocusRef.current = active;
        }
        const onFocusIn = (event: FocusEvent) => {
            const target = event.target;
            if (!(target instanceof Node)) return;
            const inside = containerRef.current?.contains(target) === true;
            focusInsideRef.current = inside;
            if (!inside && target instanceof HTMLElement && target !== document.body) {
                previousFocusRef.current = target;
            }
        };
        document.addEventListener("focusin", onFocusIn);
        return () => document.removeEventListener("focusin", onFocusIn);
    }, [visible]);

    useEffect(() => {
        if (visible) {
            wasVisibleRef.current = true;
            return;
        }
        if (!wasVisibleRef.current) return;
        wasVisibleRef.current = false;
        if (!focusInsideRef.current && !restoreOnCloseRef.current) return;
        const previous = previousFocusRef.current;
        if (previous !== null && previous.isConnected) {
            previous.focus();
            return;
        }
        const fallback = document.querySelector<HTMLElement>(
            variant === "strip"
                ? ".poph-inbox-listwrap"
                : ".poph-rail-account, .poph-account",
        );
        fallback?.focus();
    }, [visible, variant]);

    const dismiss = useCallback(() => {
        snoozeNotificationPrompt(orgId);
        setDismissed(true);
    }, [orgId]);

    useEffect(() => {
        if (!visible) return;
        const onKeyDown = (event: KeyboardEvent) => {
            if (event.key !== "Escape" || event.defaultPrevented) return;
            if (document.querySelector('[aria-modal="true"], [role="menu"]') !== null) return;
            event.preventDefault();
            restoreOnCloseRef.current = true;
            dismiss();
        };
        document.addEventListener("keydown", onKeyDown);
        return () => document.removeEventListener("keydown", onKeyDown);
    }, [visible, dismiss]);

    if (!visible) return null;

    const handleDismiss = () => {
        restoreOnCloseRef.current = true;
        dismiss();
    };

    const handleEnable = () => {
        const result = enable();
        setPending(true);
        void result.finally(() => setPending(false));
    };

    const actions = (
        <div className="poph-notify-prompt__actions">
            <SofaButton
                variant="primary"
                size="sm"
                loading={pending}
                onClick={handleEnable}
            >
                {t("notifications.promptEnable")}
            </SofaButton>
            <SofaButton variant="subtle" size="sm" disabled={pending} onClick={handleDismiss}>
                {t("notifications.promptDismiss")}
            </SofaButton>
        </div>
    );

    const icon = (
        <span className="poph-notify-prompt__icon" aria-hidden="true">
            <NotificationBellIcon size={16} />
        </span>
    );

    if (variant === "strip") {
        return (
            <div
                ref={containerRef}
                className="poph-notify-prompt poph-notify-prompt--strip"
                role="region"
                aria-labelledby={titleId}
                data-variant="strip"
            >
                {icon}
                <p className="poph-notify-prompt__title" id={titleId}>
                    {t("notifications.promptTitle")}
                </p>
                {actions}
            </div>
        );
    }

    return (
        <div
            ref={containerRef}
            className="poph-notify-prompt poph-notify-prompt--card"
            role="dialog"
            aria-modal="false"
            aria-labelledby={titleId}
            data-variant="card"
        >
            {icon}
            <div className="poph-notify-prompt__content">
                <p className="poph-notify-prompt__title" id={titleId}>
                    {t("notifications.promptTitle")}
                </p>
                <p className="poph-notify-prompt__body">{t("notifications.promptBody")}</p>
                {actions}
            </div>
        </div>
    );
}
