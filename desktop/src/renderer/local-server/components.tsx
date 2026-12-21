import { useState, type FormEvent, type ReactNode } from "react";
import type {
    LocalFolderKind,
    LocalPreferences,
    LocalServerState,
    LocalSettingsSnapshot,
} from "../../shared/bridge";
import type { TranslationKey, Translator } from "../i18n";
import { isValidProviderUrl } from "../setup/format";
import { Icon } from "./icons";
import { MASKED_TOKEN } from "./TokenCard";

export type LocalStatus = LocalServerState["status"];

export const STATUS_KEYS: Record<LocalStatus, TranslationKey> = {
    running: "local.status.running",
    stopped: "local.status.stopped",
    starting: "local.status.starting",
    restarting: "local.status.restarting",
    failed: "local.status.failed",
};

export function StatusPill({ status, t }: { status: LocalStatus; t: Translator }): ReactNode {
    return (
        <span className={`local-status local-status--${status}`} role="status" aria-live="polite">
            <span className="local-status__dot" aria-hidden="true" />
            <span className="local-status__label">{t(STATUS_KEYS[status])}</span>
        </span>
    );
}

export function ToggleRow({
    id,
    label,
    checked,
    disabled,
    onChange,
}: {
    id: string;
    label: string;
    checked: boolean;
    disabled: boolean;
    onChange: () => void;
}): ReactNode {
    const labelId = `${id}-label`;
    return (
        <div className="local-toggle">
            <span id={labelId} className="local-toggle__label">
                {label}
            </span>
            <button
                type="button"
                role="switch"
                aria-checked={checked}
                aria-labelledby={labelId}
                className={checked ? "local-toggle__switch local-toggle__switch--on" : "local-toggle__switch"}
                disabled={disabled}
                onClick={onChange}
            >
                <span className="local-toggle__knob" aria-hidden="true" />
            </button>
        </div>
    );
}

export function DetailsCard({
    t,
    address,
    version,
    folderBusy,
    actionsDisabled,
    onOpenFolder,
}: {
    t: Translator;
    address: string | null;
    version: string | null;
    folderBusy: LocalFolderKind | null;
    actionsDisabled: boolean;
    onOpenFolder: (kind: LocalFolderKind) => void;
}): ReactNode {
    const disabled = actionsDisabled || folderBusy !== null;
    return (
        <section className="local-panel local-details" aria-label={t("local.address")}>
            <div className="local-details__meta">
                <div className="local-details__col local-details__col--address">
                    <span className="local-label">{t("local.address")}</span>
                    <code className="local-mono-value">{address ?? "—"}</code>
                </div>
                <div className="local-details__col">
                    <span className="local-label">{t("local.version")}</span>
                    <code className="local-mono-value">{version !== null ? `v${version}` : "—"}</code>
                </div>
            </div>
            <div className="local-details__folders">
                <button
                    type="button"
                    className="local-button local-button--secondary local-button--compact local-button--grow"
                    onClick={() => onOpenFolder("data")}
                    disabled={disabled}
                >
                    <Icon name="folder" size={14} />
                    <span>{t("local.folders.data")}</span>
                </button>
                <button
                    type="button"
                    className="local-button local-button--secondary local-button--compact local-button--grow"
                    onClick={() => onOpenFolder("logs")}
                    disabled={disabled}
                >
                    <Icon name="file" size={14} />
                    <span>{t("local.folders.logs")}</span>
                </button>
            </div>
        </section>
    );
}

type ProviderFormError = "required" | "invalidUrl" | null;

export type ProviderSaveInput = {
    llmUrlBase: string;
    llmModel: string;
    llmApiKey: string | null;
};

export function ProviderCard({
    t,
    settings,
    busy,
    onSave,
}: {
    t: Translator;
    settings: LocalSettingsSnapshot;
    busy: boolean;
    onSave(input: ProviderSaveInput): Promise<boolean>;
}): ReactNode {
    const [urlBase, setUrlBase] = useState(settings.setup.llmUrlBase ?? "");
    const [model, setModel] = useState(settings.setup.llmModel ?? "");
    const [apiKey, setApiKey] = useState("");
    const [formError, setFormError] = useState<ProviderFormError>(null);

    function validate(): ProviderFormError {
        const url = urlBase.trim();
        if (url === "" || model.trim() === "") {
            return "required";
        }
        if (!isValidProviderUrl(url)) {
            return "invalidUrl";
        }
        return null;
    }

    async function handleSubmit(event: FormEvent<HTMLFormElement>): Promise<void> {
        event.preventDefault();
        if (busy) {
            return;
        }
        const error = validate();
        setFormError(error);
        if (error !== null) {
            return;
        }
        const key = apiKey.trim() === "" ? null : apiKey;
        const saved = await onSave({
            llmUrlBase: urlBase.trim(),
            llmModel: model.trim(),
            llmApiKey: key,
        });
        if (saved) {
            setApiKey("");
        }
    }

    const errorText =
        formError === null ? null : formError === "required" ? t("local.ai.required") : t("ai.invalidUrl");
    const keyPlaceholder = settings.setup.hasLlmKey ? MASKED_TOKEN : undefined;

    return (
        <section className="local-panel local-provider" aria-labelledby="local-provider-title">
            <h2 id="local-provider-title" className="local-panel__title">
                {t("local.ai.title")}
            </h2>
            <form className="local-provider__form" onSubmit={(event) => void handleSubmit(event)} noValidate>
                <div className="local-field-group">
                    <label className="local-field-label" htmlFor="local-provider-url">
                        {t("ai.baseUrlLabel")}
                    </label>
                    <input
                        id="local-provider-url"
                        className="local-input"
                        type="text"
                        inputMode="url"
                        autoComplete="off"
                        autoCapitalize="none"
                        autoCorrect="off"
                        spellCheck={false}
                        value={urlBase}
                        disabled={busy}
                        aria-invalid={formError !== null ? true : undefined}
                        aria-describedby={formError !== null ? "local-provider-error" : undefined}
                        onChange={(event) => {
                            setFormError(null);
                            setUrlBase(event.target.value);
                        }}
                    />
                </div>
                <div className="local-field-group">
                    <label className="local-field-label" htmlFor="local-provider-model">
                        {t("ai.modelLabel")}
                    </label>
                    <input
                        id="local-provider-model"
                        className="local-input"
                        type="text"
                        autoComplete="off"
                        autoCapitalize="none"
                        autoCorrect="off"
                        spellCheck={false}
                        value={model}
                        disabled={busy}
                        aria-invalid={formError !== null ? true : undefined}
                        aria-describedby={formError !== null ? "local-provider-error" : undefined}
                        onChange={(event) => {
                            setFormError(null);
                            setModel(event.target.value);
                        }}
                    />
                </div>
                <div className="local-field-group">
                    <label className="local-field-label" htmlFor="local-provider-key">
                        {t("ai.apiKeyLabel")}
                    </label>
                    <input
                        id="local-provider-key"
                        className="local-input"
                        type="password"
                        autoComplete="off"
                        autoCapitalize="none"
                        autoCorrect="off"
                        spellCheck={false}
                        value={apiKey}
                        placeholder={keyPlaceholder}
                        disabled={busy}
                        onChange={(event) => setApiKey(event.target.value)}
                    />
                </div>
                {errorText !== null && (
                    <p id="local-provider-error" className="local-field-error" role="alert">
                        <Icon name="alert" size={14} />
                        <span>{errorText}</span>
                    </p>
                )}
                <p className="local-hint">{t("local.ai.restartHint")}</p>
                <button
                    type="submit"
                    className="local-button local-button--primary local-button--submit"
                    disabled={busy}
                >
                    {t("local.ai.saveRestart")}
                </button>
            </form>
        </section>
    );
}

export function PreferencesCard({
    t,
    preferences,
    disabled,
    onToggle,
}: {
    t: Translator;
    preferences: LocalPreferences;
    disabled: boolean;
    onToggle: (key: keyof LocalPreferences) => void;
}): ReactNode {
    return (
        <section className="local-panel local-prefs" aria-labelledby="local-prefs-title">
            <h2 id="local-prefs-title" className="local-panel__title">
                {t("local.prefs.title")}
            </h2>
            <ToggleRow
                id="local-start-login"
                label={t("local.prefs.startLogin")}
                checked={preferences.startAtLogin}
                disabled={disabled}
                onChange={() => onToggle("startAtLogin")}
            />
            <ToggleRow
                id="local-keep-running"
                label={t("local.prefs.keepRunning")}
                checked={preferences.keepRunning}
                disabled={disabled}
                onChange={() => onToggle("keepRunning")}
            />
        </section>
    );
}

export function SwitchCard({
    t,
    disabled,
    onSwitch,
    buttonRef,
}: {
    t: Translator;
    disabled: boolean;
    onSwitch: () => void;
    buttonRef?: (node: HTMLButtonElement | null) => void;
}): ReactNode {
    return (
        <section className="local-panel local-switch">
            <span className="local-switch__label">{t("local.switchMode")}</span>
            <button
                ref={buttonRef}
                type="button"
                className="local-button local-button--link"
                onClick={onSwitch}
                disabled={disabled}
            >
                {t("local.switchRemote")}
            </button>
        </section>
    );
}
