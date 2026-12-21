import { useEffect, useRef, useState, type ReactNode } from "react";
import type { TranslationKey, Translator } from "../i18n";
import { readBridge } from "../useServerState";
import { Icon } from "./icons";

export const MASKED_TOKEN = "••••••••••••••••••••••••••";
const COPY_FEEDBACK_MS = 2000;

async function writeClipboard(text: string): Promise<boolean> {
    try {
        if (typeof navigator === "undefined") {
            return false;
        }
        if (navigator.clipboard === undefined || typeof navigator.clipboard.writeText !== "function") {
            return false;
        }
        await navigator.clipboard.writeText(text);
        return true;
    } catch {
        return false;
    }
}

export function TokenCard({
    t,
    onError,
}: {
    t: Translator;
    onError: (key: TranslationKey) => void;
}): ReactNode {
    const [token, setToken] = useState<string | null>(null);
    const [busy, setBusy] = useState<"reveal" | "copy" | null>(null);
    const [copied, setCopied] = useState(false);
    const activeRef = useRef(true);
    const seqRef = useRef(0);
    const copyTimerRef = useRef<number | null>(null);

    useEffect(() => {
        activeRef.current = true;
        return () => {
            activeRef.current = false;
            seqRef.current += 1;
            if (copyTimerRef.current !== null) {
                window.clearTimeout(copyTimerRef.current);
                copyTimerRef.current = null;
            }
        };
    }, []);

    useEffect(() => {
        function hide(): void {
            seqRef.current += 1;
            setToken(null);
            setCopied(false);
        }
        function onVisibility(): void {
            if (document.visibilityState === "hidden") {
                hide();
            }
        }
        window.addEventListener("blur", hide);
        window.addEventListener("pagehide", hide);
        document.addEventListener("visibilitychange", onVisibility);
        return () => {
            window.removeEventListener("blur", hide);
            window.removeEventListener("pagehide", hide);
            document.removeEventListener("visibilitychange", onVisibility);
        };
    }, []);

    async function handleToggle(): Promise<void> {
        if (busy !== null) {
            return;
        }
        if (token !== null) {
            seqRef.current += 1;
            setToken(null);
            setCopied(false);
            return;
        }
        const bridge = readBridge();
        if (bridge === undefined || typeof bridge.localRevealToken !== "function") {
            onError("common.actionFailed");
            return;
        }
        const seq = seqRef.current;
        setBusy("reveal");
        try {
            const result = await bridge.localRevealToken();
            if (!activeRef.current || seqRef.current !== seq) {
                return;
            }
            if (result.ok) {
                setToken(result.token);
                setCopied(false);
            } else {
                onError("common.actionFailed");
            }
        } catch {
            if (activeRef.current && seqRef.current === seq) {
                onError("common.actionFailed");
            }
        } finally {
            if (activeRef.current) {
                setBusy(null);
            }
        }
    }

    async function handleCopy(): Promise<void> {
        if (busy !== null) {
            return;
        }
        setBusy("copy");
        try {
            let value = token;
            if (value === null) {
                const bridge = readBridge();
                if (bridge === undefined || typeof bridge.localRevealToken !== "function") {
                    onError("common.actionFailed");
                    return;
                }
                const result = await bridge.localRevealToken();
                if (!activeRef.current) {
                    return;
                }
                if (!result.ok) {
                    onError("common.actionFailed");
                    return;
                }
                value = result.token;
            }
            const ok = await writeClipboard(value);
            if (!activeRef.current) {
                return;
            }
            if (!ok) {
                onError("common.actionFailed");
                return;
            }
            setCopied(true);
            if (copyTimerRef.current !== null) {
                window.clearTimeout(copyTimerRef.current);
            }
            copyTimerRef.current = window.setTimeout(() => {
                copyTimerRef.current = null;
                if (activeRef.current) {
                    setCopied(false);
                }
            }, COPY_FEEDBACK_MS);
        } catch {
            if (activeRef.current) {
                onError("common.actionFailed");
            }
        } finally {
            if (activeRef.current) {
                setBusy(null);
            }
        }
    }

    const revealed = token !== null;
    const busyAny = busy !== null;

    return (
        <section className="local-panel local-token" aria-labelledby="local-token-title">
            <div className="local-token__head">
                <h2 id="local-token-title" className="local-panel__title">
                    {t("local.token.title")}
                </h2>
                <span className="local-token__icon" aria-hidden="true">
                    <Icon name="key" size={15} />
                </span>
            </div>
            <code className="local-token__value" data-revealed={revealed ? "true" : "false"}>
                {token ?? MASKED_TOKEN}
            </code>
            {revealed && (
                <div className="setup-banner setup-banner--warn local-token__warning" role="status">
                    <Icon name="alert" size={15} className="setup-banner__icon" strokeWidth={1.6} />
                    <span className="setup-banner__text">{t("local.token.warning")}</span>
                </div>
            )}
            <div className="local-token__actions">
                <button
                    type="button"
                    className="local-button local-button--secondary local-button--compact local-button--grow"
                    onClick={() => {
                        void handleToggle();
                    }}
                    disabled={busyAny}
                >
                    <Icon name={revealed ? "eye_off" : "eye"} size={14} />
                    <span>{revealed ? t("local.token.hide") : t("local.token.show")}</span>
                </button>
                <button
                    type="button"
                    className="local-button local-button--secondary local-button--compact"
                    onClick={() => {
                        void handleCopy();
                    }}
                    disabled={busyAny}
                >
                    <Icon name="copy" size={14} />
                    <span>{copied ? t("local.token.copied") : t("local.token.copy")}</span>
                </button>
            </div>
        </section>
    );
}
