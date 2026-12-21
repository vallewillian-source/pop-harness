import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import type {
    LocalFolderKind,
    LocalPreferences,
    LocalServerState,
    LocalSettingsSnapshot,
    LocalSetupUpdate,
} from "../../shared/bridge";
import type { TranslationKey, Translator } from "../i18n";
import { serverAddress } from "../setup/format";
import { SetupBrand } from "../setup/components";
import { readBridge } from "../useServerState";
import {
    DetailsCard,
    PreferencesCard,
    ProviderCard,
    STATUS_KEYS,
    StatusPill,
    SwitchCard,
    type LocalStatus,
    type ProviderSaveInput,
} from "./components";
import { Icon } from "./icons";
import { StopServerDialog } from "./StopServerDialog";
import { TokenCard } from "./TokenCard";

const POLL_INTERVAL_MS = 1000;
const TITLE_ID = "local-server-title";

type PendingServerAction = "starting" | "stopping" | "restarting";

function formatVersion(version: string | null): string | null {
    if (version === null) {
        return null;
    }
    const trimmed = version.trim();
    if (trimmed === "") {
        return null;
    }
    const match = /(\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?)/.exec(trimmed);
    if (match !== null && match[1] !== undefined) {
        return `v${match[1]}`;
    }
    return trimmed.startsWith("v") ? trimmed : `v${trimmed}`;
}

export function LocalServerPage({
    t,
    fallbackOrigin,
    initialLocal,
    initialSettings,
}: {
    t: Translator;
    fallbackOrigin: string | null;
    initialLocal: LocalServerState;
    initialSettings: LocalSettingsSnapshot;
}): ReactNode {
    const [local, setLocal] = useState<LocalServerState>(initialLocal);
    const [settings, setSettings] = useState<LocalSettingsSnapshot>(initialSettings);
    const [pendingServer, setPendingServer] = useState<PendingServerAction | null>(null);
    const [savingAi, setSavingAi] = useState(false);
    const [savingPref, setSavingPref] = useState<keyof LocalPreferences | null>(null);
    const [folderBusy, setFolderBusy] = useState<LocalFolderKind | null>(null);
    const [actionError, setActionError] = useState<TranslationKey | null>(null);
    const [confirmOpen, setConfirmOpen] = useState(false);
    const [switching, setSwitching] = useState(false);
    const [switchFailed, setSwitchFailed] = useState(false);
    const mountedRef = useRef(true);
    const seqRef = useRef(0);
    const serverRef = useRef(false);
    const aiRef = useRef(false);
    const prefRef = useRef(false);
    const folderRef = useRef(false);
    const switchingRef = useRef(false);
    const switchButtonRef = useRef<HTMLButtonElement | null>(null);

    const applyLocal = useCallback((next: LocalServerState): void => {
        seqRef.current += 1;
        setLocal(next);
    }, []);

    useEffect(() => {
        mountedRef.current = true;
        return () => {
            mountedRef.current = false;
        };
    }, []);

    useEffect(() => {
        const heading = document.getElementById(TITLE_ID);
        heading?.focus();
    }, []);

    useEffect(() => {
        const bridge = readBridge();
        if (bridge === undefined || typeof bridge.localState !== "function") {
            return;
        }
        const timer = window.setInterval(() => {
            const seq = seqRef.current;
            bridge
                .localState()
                .then((next) => {
                    if (mountedRef.current && seqRef.current === seq) {
                        applyLocal(next);
                    }
                })
                .catch(() => undefined);
        }, POLL_INTERVAL_MS);
        return () => {
            window.clearInterval(timer);
        };
    }, [applyLocal]);

    const displayedStatus: LocalStatus =
        pendingServer === "starting"
            ? "starting"
            : pendingServer === "restarting"
              ? "restarting"
              : local.status;

    const serverBusy = pendingServer !== null;
    const controlsDisabled = serverBusy || savingAi;

    async function runServerAction(
        kind: PendingServerAction,
        action: "start" | "stop" | "restart",
    ): Promise<void> {
        if (serverRef.current || aiRef.current) {
            return;
        }
        setActionError(null);
        const bridge = readBridge();
        if (bridge === undefined) {
            setActionError("common.actionFailed");
            return;
        }
        serverRef.current = true;
        setPendingServer(kind);
        try {
            const next =
                action === "restart"
                    ? await bridge.localRestart()
                    : action === "stop"
                      ? await bridge.localStop()
                      : await bridge.localStart();
            if (mountedRef.current) {
                applyLocal(next);
            }
        } catch {
            if (mountedRef.current) {
                setActionError("common.actionFailed");
            }
        } finally {
            serverRef.current = false;
            if (mountedRef.current) {
                setPendingServer(null);
            }
        }
    }

    async function handleSaveProvider(input: ProviderSaveInput): Promise<boolean> {
        if (aiRef.current || serverRef.current) {
            return false;
        }
        setActionError(null);
        const bridge = readBridge();
        if (bridge === undefined || typeof bridge.localSettingsSet !== "function") {
            setActionError("common.actionFailed");
            return false;
        }
        aiRef.current = true;
        setSavingAi(true);
        try {
            const setup: LocalSetupUpdate = {
                llmUrlBase: input.llmUrlBase,
                llmModel: input.llmModel,
            };
            if (input.llmApiKey !== null) {
                setup.llmApiKey = input.llmApiKey;
            }
            const result = await bridge.localSettingsSet({ setup });
            if (!mountedRef.current) {
                return false;
            }
            if (!result.ok) {
                setActionError("common.actionFailed");
                return false;
            }
            setSettings(result.settings);
            if (typeof bridge.localRestart !== "function") {
                setActionError("common.actionFailed");
                return true;
            }
            setPendingServer("restarting");
            try {
                const next = await bridge.localRestart();
                if (mountedRef.current) {
                    applyLocal(next);
                }
            } catch {
                if (mountedRef.current) {
                    setActionError("common.actionFailed");
                }
            } finally {
                if (mountedRef.current) {
                    setPendingServer(null);
                }
            }
            return true;
        } catch {
            if (mountedRef.current) {
                setActionError("common.actionFailed");
            }
            return false;
        } finally {
            aiRef.current = false;
            if (mountedRef.current) {
                setSavingAi(false);
            }
        }
    }

    async function handleTogglePreference(key: keyof LocalPreferences): Promise<void> {
        if (prefRef.current) {
            return;
        }
        setActionError(null);
        const bridge = readBridge();
        if (bridge === undefined || typeof bridge.localSettingsSet !== "function") {
            setActionError("common.actionFailed");
            return;
        }
        const current = settings[key];
        const next = !current;
        prefRef.current = true;
        setSettings((value) => ({ ...value, [key]: next }));
        setSavingPref(key);
        try {
            const update = key === "startAtLogin" ? { startAtLogin: next } : { keepRunning: next };
            const result = await bridge.localSettingsSet(update);
            if (!mountedRef.current) {
                return;
            }
            if (!result.ok) {
                setSettings((value) => ({ ...value, [key]: current }));
                setActionError("common.actionFailed");
                return;
            }
            setSettings(result.settings);
        } catch {
            if (mountedRef.current) {
                setSettings((value) => ({ ...value, [key]: current }));
                setActionError("common.actionFailed");
            }
        } finally {
            prefRef.current = false;
            if (mountedRef.current) {
                setSavingPref(null);
            }
        }
    }

    async function handleOpenFolder(kind: LocalFolderKind): Promise<void> {
        if (folderRef.current) {
            return;
        }
        setActionError(null);
        const bridge = readBridge();
        if (bridge === undefined || typeof bridge.localOpenFolder !== "function") {
            setActionError("common.actionFailed");
            return;
        }
        folderRef.current = true;
        setFolderBusy(kind);
        try {
            const result = await bridge.localOpenFolder(kind);
            if (mountedRef.current && !result.ok) {
                setActionError("common.actionFailed");
            }
        } catch {
            if (mountedRef.current) {
                setActionError("common.actionFailed");
            }
        } finally {
            folderRef.current = false;
            if (mountedRef.current) {
                setFolderBusy(null);
            }
        }
    }

    function openSwitchDialog(): void {
        if (switchingRef.current || switching || serverBusy || savingAi) {
            return;
        }
        setSwitchFailed(false);
        setConfirmOpen(true);
    }

    function cancelSwitchDialog(): void {
        if (switchingRef.current || switching) {
            return;
        }
        setSwitchFailed(false);
        setConfirmOpen(false);
    }

    async function confirmSwitchDialog(): Promise<void> {
        if (switchingRef.current || switching) {
            return;
        }
        setSwitchFailed(false);
        const bridge = readBridge();
        if (bridge === undefined || typeof bridge.choose !== "function") {
            setSwitchFailed(true);
            return;
        }
        switchingRef.current = true;
        setSwitching(true);
        try {
            await bridge.choose("remote");
            if (mountedRef.current) {
                setConfirmOpen(false);
                setSwitching(false);
            }
        } catch {
            if (mountedRef.current) {
                setSwitchFailed(true);
                setSwitching(false);
            }
        } finally {
            switchingRef.current = false;
        }
    }

    let bannerMessage: string | null = null;
    if (actionError !== null) {
        bannerMessage = t(actionError);
    } else if (displayedStatus === "failed") {
        const error = local.lastError;
        bannerMessage =
            error !== null && error.trim() !== ""
                ? t("local.failedBanner", { error })
                : t("local.status.failed");
    }

    const address = serverAddress(local.port, fallbackOrigin);
    const togglesDisabled = savingPref !== null || switching;

    return (
        <main className="local-server-page">
            <div className="local-server-shell" aria-hidden={confirmOpen ? true : undefined}>
                <header className="local-server-header">
                    <div className="local-server-heading">
                        <SetupBrand t={t} />
                        <p className="local-visually-hidden">{t("local.eyebrow")}</p>
                        <h1 id={TITLE_ID} className="local-server-title" tabIndex={-1}>
                            {t("local.title")}
                        </h1>
                    </div>
                    <div className="local-server-controls">
                        <StatusPill status={displayedStatus} t={t} />
                        {(displayedStatus === "starting" || displayedStatus === "restarting") && (
                            <button
                                type="button"
                                className="local-button local-button--secondary local-button--outlined local-button--compact"
                                disabled
                            >
                                <Icon name="loader" size={14} className="setup-spin" />
                                <span>{t(STATUS_KEYS[displayedStatus])}</span>
                            </button>
                        )}
                        {displayedStatus === "running" && (
                            <>
                                <button
                                    type="button"
                                    className="local-button local-button--secondary local-button--outlined local-button--compact"
                                    onClick={() => {
                                        void runServerAction("restarting", "restart");
                                    }}
                                    disabled={controlsDisabled}
                                >
                                    <Icon name="refresh" size={14} />
                                    <span>{t("local.restart")}</span>
                                </button>
                                <button
                                    type="button"
                                    className="local-button local-button--secondary local-button--outlined local-button--compact"
                                    onClick={() => {
                                        void runServerAction("stopping", "stop");
                                    }}
                                    disabled={controlsDisabled}
                                >
                                    <Icon name="power" size={14} />
                                    <span>{t("local.stop")}</span>
                                </button>
                            </>
                        )}
                        {(displayedStatus === "stopped" || displayedStatus === "failed") && (
                            <button
                                type="button"
                                className="local-button local-button--primary local-button--compact local-button--auto"
                                onClick={() => {
                                    void runServerAction("starting", "start");
                                }}
                                disabled={controlsDisabled}
                            >
                                <Icon name="power" size={14} />
                                <span>{t("local.start")}</span>
                            </button>
                        )}
                    </div>
                </header>
                {bannerMessage !== null && (
                    <div className="setup-banner setup-banner--danger local-server-banner" role="alert">
                        <Icon name="alert" size={15} className="setup-banner__icon" strokeWidth={1.6} />
                        <span className="setup-banner__text">{bannerMessage}</span>
                    </div>
                )}
                <div className="local-server-grid">
                    <div className="local-server-col">
                        <DetailsCard
                            t={t}
                            address={address}
                            version={formatVersion(local.version)}
                            folderBusy={folderBusy}
                            actionsDisabled={serverBusy || savingAi}
                            onOpenFolder={(kind) => {
                                void handleOpenFolder(kind);
                            }}
                        />
                        <ProviderCard
                            t={t}
                            settings={settings}
                            busy={savingAi || serverBusy}
                            onSave={handleSaveProvider}
                        />
                    </div>
                    <div className="local-server-col">
                        <PreferencesCard
                            t={t}
                            preferences={{
                                startAtLogin: settings.startAtLogin,
                                keepRunning: settings.keepRunning,
                            }}
                            disabled={togglesDisabled}
                            onToggle={(key) => {
                                void handleTogglePreference(key);
                            }}
                        />
                        <TokenCard
                            t={t}
                            onError={(key) => {
                                setActionError(key);
                            }}
                        />
                        <SwitchCard
                            t={t}
                            disabled={switching || serverBusy || savingAi}
                            onSwitch={openSwitchDialog}
                            buttonRef={(node) => {
                                switchButtonRef.current = node;
                            }}
                        />
                    </div>
                </div>
            </div>
            {confirmOpen && (
                <StopServerDialog
                    t={t}
                    busy={switching}
                    failed={switchFailed}
                    onCancel={cancelSwitchDialog}
                    onConfirm={() => {
                        void confirmSwitchDialog();
                    }}
                    returnFocusRef={switchButtonRef}
                />
            )}
        </main>
    );
}
