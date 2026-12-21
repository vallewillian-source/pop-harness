import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import type { ProbeErrorCode, SaveServerErrorCode } from "../shared/bridge";
import { normalizeServerInput, type ServerInputErrorCode } from "../shared/url";
import { AlertIcon, Brand } from "./Brand";
import { createTranslator, resolveLocale, type TranslationKey } from "./i18n";
import { Icon } from "./setup/icons";
import { readBridge, useServerState } from "./useServerState";

const INPUT_ERROR_KEYS: Record<ServerInputErrorCode, TranslationKey> = {
    empty: "connect.error.empty",
    invalid_input: "connect.error.invalid_input",
    invalid_scheme: "connect.error.invalid_scheme",
    invalid_url: "connect.error.invalid_url",
    invalid_host: "connect.error.invalid_host",
    invalid_port: "connect.error.invalid_port",
    credentials_not_allowed: "connect.error.credentials_not_allowed",
    path_not_allowed: "connect.error.path_not_allowed",
    query_not_allowed: "connect.error.query_not_allowed",
    fragment_not_allowed: "connect.error.fragment_not_allowed",
};

const PROBE_ERROR_KEYS: Record<ProbeErrorCode, TranslationKey> = {
    invalid_address: "probe.error.invalid_address",
    unreachable: "probe.error.unreachable",
    timeout: "probe.error.timeout",
    tls_error: "probe.error.tls_error",
    not_harness: "probe.error.not_harness",
    invalid_response: "probe.error.invalid_response",
};

const SAVE_ERROR_KEYS: Record<SaveServerErrorCode, TranslationKey> = {
    invalid_address: "save.error.invalid_address",
    not_prompt_mode: "save.error.not_prompt_mode",
    write_failed: "save.error.write_failed",
};

const ADDRESS_ID = "connect-address";
const HINT_ID = "connect-address-hint";
const PREVIEW_ID = "connect-address-preview";
const ERROR_ID = "connect-address-error";
const WARNING_ID = "connect-address-warning";
const TITLE_ID = "connect-title";

export function ConnectPage() {
    const serverState = useServerState();
    const ready = serverState.status === "ready" ? serverState.state : null;
    const locale = resolveLocale(ready?.locale);
    const t = useMemo(() => createTranslator(locale), [locale]);

    const [value, setValue] = useState<string | null>(null);
    const [dirty, setDirty] = useState(false);
    const [submitted, setSubmitted] = useState(false);
    const [probing, setProbing] = useState(false);
    const [saving, setSaving] = useState(false);
    const [cancelling, setCancelling] = useState(false);
    const [probeError, setProbeError] = useState<ProbeErrorCode | null>(null);
    const [saveError, setSaveError] = useState<SaveServerErrorCode | null>(null);
    const [requestFailed, setRequestFailed] = useState(false);
    const [cancelFailed, setCancelFailed] = useState(false);
    const [backingToChoice, setBackingToChoice] = useState(false);

    const inputRef = useRef<HTMLInputElement>(null);
    const submitInFlight = useRef(false);
    const cancelInFlight = useRef(false);
    const backInFlight = useRef(false);
    const cancelled = useRef(false);

    const productName = ready?.profile.productName ?? "";
    const canCancel = ready !== null && ready.canCancel;
    const busy = probing || saving;

    useEffect(() => {
        document.documentElement.lang = locale;
    }, [locale]);

    useEffect(() => {
        if (ready !== null) {
            document.title = t("connect.documentTitle", { product: ready.profile.productName });
        }
    }, [ready, t]);

    const currentValue = value ?? ready?.server ?? "";
    const normalized = useMemo(() => normalizeServerInput(currentValue), [currentValue]);

    let validationKey: TranslationKey | null = null;
    if (!normalized.ok && (dirty || submitted)) {
        validationKey = INPUT_ERROR_KEYS[normalized.code];
    }

    const previewOrigin = normalized.ok && currentValue.trim().length > 0 ? normalized.origin : null;
    const warningShown = normalized.ok && normalized.warning === "insecure_http";

    let alertMessage: string | null = null;
    if (probeError !== null) {
        alertMessage = t(PROBE_ERROR_KEYS[probeError], { product: productName });
    } else if (saveError !== null) {
        alertMessage = t(SAVE_ERROR_KEYS[saveError], { product: productName });
    } else if (requestFailed || cancelFailed) {
        alertMessage = t("common.actionFailed");
    }

    const describedBy = [
        HINT_ID,
        previewOrigin !== null ? PREVIEW_ID : null,
        validationKey !== null ? ERROR_ID : null,
        warningShown ? WARNING_ID : null,
    ]
        .filter((id): id is string => id !== null)
        .join(" ");

    function clearErrors(): void {
        setProbeError(null);
        setSaveError(null);
        setRequestFailed(false);
        setCancelFailed(false);
    }

    async function handleSubmit(event: FormEvent<HTMLFormElement>): Promise<void> {
        event.preventDefault();
        if (ready === null || submitInFlight.current || cancelling) {
            return;
        }
        setSubmitted(true);
        clearErrors();
        if (!normalized.ok) {
            inputRef.current?.focus();
            return;
        }
        const bridge = readBridge();
        if (bridge === undefined) {
            setRequestFailed(true);
            return;
        }
        const origin = normalized.origin;
        submitInFlight.current = true;
        setProbing(true);
        try {
            const probe = await bridge.testServer(currentValue);
            if (cancelled.current) {
                return;
            }
            if (!probe.ok) {
                setProbeError(probe.code);
                return;
            }
            setProbing(false);
            setSaving(true);
            const saved = await bridge.saveServer(origin);
            if (cancelled.current) {
                return;
            }
            if (!saved.ok) {
                setSaveError(saved.code);
            }
        } catch {
            if (!cancelled.current) {
                setRequestFailed(true);
            }
        } finally {
            submitInFlight.current = false;
            setProbing(false);
            setSaving(false);
        }
    }

    const handleBackToChoice = useCallback(async (): Promise<void> => {
        if (backInFlight.current) {
            return;
        }
        const bridge = readBridge();
        if (bridge === undefined || typeof bridge.backToChoice !== "function") {
            setRequestFailed(true);
            return;
        }
        backInFlight.current = true;
        setBackingToChoice(true);
        setRequestFailed(false);
        try {
            await bridge.backToChoice();
        } catch {
            setRequestFailed(true);
        } finally {
            backInFlight.current = false;
            setBackingToChoice(false);
        }
    }, []);

    const handleCancel = useCallback(async (): Promise<void> => {
        if (!canCancel || cancelInFlight.current) {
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
            await bridge.cancel("back");
            cancelled.current = true;
        } catch {
            setCancelFailed(true);
        } finally {
            cancelInFlight.current = false;
            setCancelling(false);
        }
    }, [canCancel]);

    useEffect(() => {
        if (!canCancel) {
            return;
        }
        function onKeyDown(event: KeyboardEvent): void {
            if (event.key !== "Escape" || event.defaultPrevented) {
                return;
            }
            event.preventDefault();
            void handleCancel();
        }
        document.addEventListener("keydown", onKeyDown);
        return () => {
            document.removeEventListener("keydown", onKeyDown);
        };
    }, [canCancel, handleCancel]);

    function handleChange(next: string): void {
        setValue(next);
        setDirty(true);
        clearErrors();
    }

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

    const showBackToChoice =
        ready.local.enabled && typeof window.desktop?.backToChoice === "function";

    return (
        <main className="local-page">
            <section className="local-card" aria-labelledby={TITLE_ID}>
                {showBackToChoice && (
                    <button
                        type="button"
                        className="local-back-link"
                        onClick={() => {
                            void handleBackToChoice();
                        }}
                        disabled={backingToChoice || busy || cancelling}
                    >
                        <Icon name="arrow_left" size={14} strokeWidth={1.7} className="local-back-link__icon" />
                        {t("connect.backToChoice")}
                    </button>
                )}
                <Brand logoDataUrl={ready.logoDataUrl} productName={productName} />
                <header className="local-card__head">
                    <p className="local-card__eyebrow">{t("connect.eyebrow")}</p>
                    <h1 id={TITLE_ID} className="local-card__title">
                        {t("connect.title", { product: productName })}
                    </h1>
                    <p className="local-card__subtitle">{t("connect.subtitle", { product: productName })}</p>
                </header>
                {alertMessage !== null && (
                    <div className="local-alert local-alert--danger" role="alert">
                        <AlertIcon />
                        <span>{alertMessage}</span>
                    </div>
                )}
                <form className="local-form" onSubmit={handleSubmit} noValidate aria-busy={busy || undefined}>
                    <div className="local-field">
                        <label className="local-field__label" htmlFor={ADDRESS_ID}>
                            {t("connect.addressLabel")}
                        </label>
                        <input
                            id={ADDRESS_ID}
                            ref={inputRef}
                            className="local-input"
                            type="text"
                            inputMode="url"
                            autoComplete="url"
                            autoCapitalize="none"
                            autoCorrect="off"
                            spellCheck={false}
                            placeholder={t("connect.addressPlaceholder")}
                            value={currentValue}
                            disabled={busy || cancelling}
                            autoFocus
                            aria-invalid={validationKey !== null ? true : undefined}
                            aria-describedby={describedBy}
                            onChange={(event) => handleChange(event.target.value)}
                        />
                        <p id={HINT_ID} className="local-field__hint">
                            {t("connect.addressHint")}
                        </p>
                        <div className="local-field__status" aria-live="polite">
                            {previewOrigin !== null && (
                                <p id={PREVIEW_ID} className="local-field__preview">
                                    <span>{t("connect.normalizedLabel")}</span>
                                    <code className="local-origin">{previewOrigin}</code>
                                </p>
                            )}
                            {validationKey !== null && (
                                <p id={ERROR_ID} className="local-field__error" role="alert">
                                    <AlertIcon />
                                    <span>{t(validationKey)}</span>
                                </p>
                            )}
                            {warningShown && (
                                <p id={WARNING_ID} className="local-alert local-alert--warning" role="status">
                                    <AlertIcon />
                                    <span>{t("connect.insecureHttpWarning")}</span>
                                </p>
                            )}
                        </div>
                    </div>
                    <div className="local-actions">
                        <button
                            type="submit"
                            className="local-button local-button--primary"
                            disabled={busy || cancelling}
                        >
                            {busy ? t("connect.connecting") : t("connect.submit")}
                        </button>
                        {canCancel && (
                            <button
                                type="button"
                                className="local-button local-button--secondary"
                                onClick={() => {
                                    void handleCancel();
                                }}
                                disabled={cancelling}
                            >
                                {cancelling ? t("connect.cancelling") : t("connect.cancel")}
                            </button>
                        )}
                    </div>
                    <p className="local-visually-hidden" role="status" aria-live="polite">
                        {busy ? t("connect.connecting") : ""}
                    </p>
                </form>
            </section>
        </main>
    );
}
