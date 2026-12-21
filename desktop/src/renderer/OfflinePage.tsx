import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ProbeErrorCode } from "../shared/bridge";
import { AlertIcon, Brand } from "./Brand";
import { SetupBrand } from "./setup/components";
import { createTranslator, resolveLocale, type TranslationKey } from "./i18n";
import { readBridge, useServerState } from "./useServerState";

const RETRY_DELAY_SECONDS = 10;

const PROBE_ERROR_KEYS: Record<ProbeErrorCode, TranslationKey> = {
    invalid_address: "probe.error.invalid_address",
    unreachable: "probe.error.unreachable",
    timeout: "probe.error.timeout",
    tls_error: "probe.error.tls_error",
    not_harness: "probe.error.not_harness",
    invalid_response: "probe.error.invalid_response",
};

const TITLE_ID = "offline-title";

export function OfflinePage() {
    const serverState = useServerState();
    const ready = serverState.status === "ready" ? serverState.state : null;
    const locale = resolveLocale(ready?.locale);
    const t = useMemo(() => createTranslator(locale), [locale]);

    const [secondsLeft, setSecondsLeft] = useState(RETRY_DELAY_SECONDS);
    const [retrying, setRetrying] = useState(false);
    const [cancelling, setCancelling] = useState(false);
    const [openingLocal, setOpeningLocal] = useState(false);
    const [probeError, setProbeError] = useState<ProbeErrorCode | null>(null);
    const [requestFailed, setRequestFailed] = useState(false);
    const [cancelFailed, setCancelFailed] = useState(false);

    const retryInFlight = useRef(false);
    const cancelInFlight = useRef(false);
    const localInFlight = useRef(false);

    const productName = ready?.profile.productName ?? "";
    const promptMode = ready !== null && ready.profile.server.mode === "prompt";
    const showLocalLink = ready !== null && ready.local.serverKind === "local";
    const isReady = ready !== null;

    useEffect(() => {
        document.documentElement.lang = locale;
    }, [locale]);

    useEffect(() => {
        if (ready !== null) {
            document.title = t("offline.documentTitle", { product: ready.profile.productName });
        }
    }, [ready, t]);

    const runRetry = useCallback(async (): Promise<void> => {
        if (retryInFlight.current) {
            return;
        }
        const bridge = readBridge();
        if (bridge === undefined) {
            setRequestFailed(true);
            return;
        }
        retryInFlight.current = true;
        setRetrying(true);
        setProbeError(null);
        setRequestFailed(false);
        setCancelFailed(false);
        setSecondsLeft(RETRY_DELAY_SECONDS);
        try {
            const result = await bridge.retry();
            if (!result.ok) {
                setProbeError(result.code);
            }
        } catch {
            setRequestFailed(true);
        } finally {
            retryInFlight.current = false;
            setRetrying(false);
            setSecondsLeft(RETRY_DELAY_SECONDS);
        }
    }, []);

    useEffect(() => {
        if (!isReady || retrying || openingLocal) {
            return;
        }
        if (secondsLeft <= 0) {
            void runRetry();
            return;
        }
        const timer = window.setTimeout(() => {
            setSecondsLeft((current) => current - 1);
        }, 1000);
        return () => {
            window.clearTimeout(timer);
        };
    }, [isReady, retrying, openingLocal, secondsLeft, runRetry]);

    const handleManualRetry = useCallback((): void => {
        if (retrying || cancelling || openingLocal) {
            return;
        }
        setSecondsLeft(RETRY_DELAY_SECONDS);
        void runRetry();
    }, [retrying, cancelling, openingLocal, runRetry]);

    const handleChangeServer = useCallback(async (): Promise<void> => {
        if (!promptMode || retrying || openingLocal || cancelInFlight.current) {
            return;
        }
        const bridge = readBridge();
        if (bridge === undefined) {
            setRequestFailed(true);
            return;
        }
        cancelInFlight.current = true;
        setCancelling(true);
        setCancelFailed(false);
        setRequestFailed(false);
        try {
            await bridge.cancel("change_server");
        } catch {
            setCancelFailed(true);
        } finally {
            cancelInFlight.current = false;
            setCancelling(false);
        }
    }, [promptMode, retrying, openingLocal]);

    const handleOpenLocal = useCallback(async (): Promise<void> => {
        if (!showLocalLink || retrying || cancelling || localInFlight.current) {
            return;
        }
        const bridge = readBridge();
        if (bridge === undefined) {
            setRequestFailed(true);
            return;
        }
        localInFlight.current = true;
        setOpeningLocal(true);
        setCancelFailed(false);
        setRequestFailed(false);
        try {
            await bridge.choose("local");
        } catch {
            setCancelFailed(true);
        } finally {
            localInFlight.current = false;
            setOpeningLocal(false);
        }
    }, [showLocalLink, retrying, cancelling]);

    if (serverState.status === "loading") {
        return (
            <main className="local-page">
                <section className="local-card" aria-busy="true">
                    <p className="local-card__subtitle" role="status" aria-live="polite">
                        {t("common.loading")}
                    </p>
                </section>
            </main>
        );
    }

    if (serverState.status === "unavailable" || ready === null) {
        return (
            <main className="local-page">
                <section className="local-card">
                    <div className="local-alert local-alert--danger" role="alert">
                        <AlertIcon />
                        <span>{t("common.loadError")}</span>
                    </div>
                </section>
            </main>
        );
    }

    const address =
        ready.server ??
        (ready.profile.server.mode === "fixed" ? ready.profile.server.url : null) ??
        (ready.local.serverKind === "local" ? ready.local.origin : null);

    let alertMessage: string | null = null;
    if (probeError !== null) {
        alertMessage = t(PROBE_ERROR_KEYS[probeError], { product: productName });
    } else if (requestFailed || cancelFailed) {
        alertMessage = t("common.actionFailed");
    }

    const countdownText = retrying ? t("offline.retrying") : t("offline.retryIn", { seconds: secondsLeft });

    return (
        <main className={showLocalLink ? "local-page local-page--local" : "local-page"}>
            <section
                className={showLocalLink ? "local-card local-card--offline-local" : "local-card"}
                aria-labelledby={TITLE_ID}
            >
                {showLocalLink ? (
                    <SetupBrand t={t} />
                ) : (
                    <Brand logoDataUrl={ready.logoDataUrl} productName={productName} />
                )}
                <header className="local-card__head">
                    <p className="local-card__eyebrow">{t("offline.eyebrow")}</p>
                    <h1 id={TITLE_ID} className="local-card__title">
                        {t("offline.title")}
                    </h1>
                    <p className="local-card__subtitle">{t("offline.hint")}</p>
                </header>
                {alertMessage !== null && (
                    <div className="local-alert local-alert--danger" role="alert">
                        <AlertIcon />
                        <span>{alertMessage}</span>
                    </div>
                )}
                {showLocalLink ? (
                    <div className="local-address local-address--boxed">
                        <p className="local-address__label">{t("offline.addressLabel")}</p>
                        {address !== null ? (
                            <code className="local-address__value">{address}</code>
                        ) : (
                            <p className="local-field__hint">{t("offline.noSavedServer")}</p>
                        )}
                    </div>
                ) : (
                    <div className="local-address">
                        <p className="local-field__label">{t("offline.addressLabel")}</p>
                        {address !== null ? (
                            <code className="local-address__value">{address}</code>
                        ) : (
                            <p className="local-field__hint">{t("offline.noSavedServer")}</p>
                        )}
                    </div>
                )}
                <div className="local-actions">
                    <button
                        type="button"
                        className="local-button local-button--primary"
                        onClick={handleManualRetry}
                        disabled={retrying || cancelling || openingLocal}
                    >
                        {retrying ? t("offline.retrying") : t("offline.retry")}
                    </button>
                    {promptMode && (
                        <button
                            type="button"
                            className="local-button local-button--secondary"
                            onClick={() => {
                                void handleChangeServer();
                            }}
                            disabled={cancelling || retrying || openingLocal}
                        >
                            {cancelling ? t("connect.cancelling") : t("offline.changeServer")}
                        </button>
                    )}
                </div>
                <div className="local-offline-footer">
                    <p className="local-countdown">{countdownText}</p>
                    {showLocalLink && (
                        <button
                            type="button"
                            className="local-link"
                            onClick={() => {
                                void handleOpenLocal();
                            }}
                            disabled={openingLocal || retrying || cancelling}
                        >
                            {t("offline.localServer")}
                        </button>
                    )}
                </div>
                <p className="local-visually-hidden" role="status" aria-live="polite">
                    {retrying ? t("offline.retrying") : ""}
                </p>
            </section>
        </main>
    );
}
