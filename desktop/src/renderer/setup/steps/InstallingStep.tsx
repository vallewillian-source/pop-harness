import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import type { LocalServerState, LocalStepOutcome, ProvisionStepId } from "../../../shared/bridge";
import type { TranslationKey, Translator } from "../../i18n";
import { readBridge } from "../../useServerState";
import { Banner, InstallRow, SetupBrand, SetupHead, type InstallRowStatus } from "../components";
import { Icon } from "../icons";

const TITLE_ID = "setup-install-title";

export const LOCAL_STATE_POLL_MS = 500;

export type InstallRowId = "dirs" | "config" | "db" | "model" | "start" | "org";

type RowState = "pending" | "active" | "done" | "error" | "skipped";

type InstallSpec = {
    id: InstallRowId;
    labelKey: TranslationKey;
    provision: readonly ProvisionStepId[];
};

const INSTALL_ROWS: readonly InstallSpec[] = [
    { id: "dirs", labelKey: "install.step.dirs", provision: ["check"] },
    { id: "config", labelKey: "install.step.config", provision: ["config", "token"] },
    { id: "db", labelKey: "install.step.db", provision: ["migrate"] },
    { id: "model", labelKey: "install.step.model", provision: ["model"] },
    { id: "start", labelKey: "install.step.start", provision: [] },
    { id: "org", labelKey: "install.step.org", provision: ["organization"] },
];

const ROW_STATE_TO_STATUS: Record<Exclude<RowState, "skipped">, InstallRowStatus> = {
    pending: "pending",
    active: "active",
    done: "done",
    error: "error",
};

function initialRowStates(localState: LocalServerState): Record<InstallRowId, RowState> {
    const completed = new Set(localState.completedSteps);
    const states = {} as Record<InstallRowId, RowState>;
    for (const row of INSTALL_ROWS) {
        const done =
            row.provision.length > 0 && row.provision.every((step) => completed.has(step));
        states[row.id] = done ? "done" : "pending";
    }
    return states;
}

function firstUnfinished(states: Record<InstallRowId, RowState>): number {
    return INSTALL_ROWS.findIndex((row) => states[row.id] !== "done" && states[row.id] !== "skipped");
}

function copyState(state: LocalServerState): LocalServerState {
    return { ...state, completedSteps: [...state.completedSteps] };
}

export function InstallingStep({
    t,
    productName,
    localState,
    onComplete,
    onBackToWelcome,
}: {
    t: Translator;
    productName: string;
    localState: LocalServerState;
    onComplete: (state: LocalServerState) => void;
    onBackToWelcome: () => void;
}): ReactNode {
    const [rowStates, setRowStates] = useState<Record<InstallRowId, RowState>>(() => initialRowStates(localState));
    const [phase, setPhase] = useState<"running" | "error" | "cancelled">("running");
    const [activeRow, setActiveRow] = useState<InstallRowId | null>(null);
    const [errorInfo, setErrorInfo] = useState<{ rowId: InstallRowId; message: string } | null>(null);
    const [cancelling, setCancelling] = useState(false);
    const [observed, setObserved] = useState<LocalServerState>(localState);

    const rowStatesRef = useRef(rowStates);
    const activeRowRef = useRef<InstallRowId | null>(null);
    const observedRef = useRef(localState);
    const cancelledRef = useRef(false);
    const runnerActiveRef = useRef(false);
    const startedRef = useRef(false);
    const mountedRef = useRef(true);
    const completeRef = useRef(onComplete);
    completeRef.current = onComplete;

    const recordObserved = useCallback((state: LocalServerState): void => {
        observedRef.current = state;
        if (mountedRef.current) {
            setObserved(state);
        }
    }, []);

    const updateRow = useCallback((id: InstallRowId, state: RowState): void => {
        rowStatesRef.current = { ...rowStatesRef.current, [id]: state };
        if (mountedRef.current) {
            setRowStates(rowStatesRef.current);
        }
    }, []);

    const finishCancelled = useCallback(async (): Promise<void> => {
        const bridge = readBridge();
        if (bridge !== undefined) {
            try {
                await bridge.localStop();
            } catch {
                void 0;
            }
        }
        const current = rowStatesRef.current;
        const next = { ...current };
        let changed = false;
        for (const row of INSTALL_ROWS) {
            if (next[row.id] === "active" || next[row.id] === "error") {
                next[row.id] = "pending";
                changed = true;
            }
        }
        if (changed) {
            rowStatesRef.current = next;
        }
        activeRowRef.current = null;
        if (mountedRef.current) {
            if (changed) {
                setRowStates(next);
            }
            setActiveRow(null);
            setErrorInfo(null);
            setCancelling(false);
            setPhase("cancelled");
        }
    }, []);

    const runFrom = useCallback(
        async (startIndex: number): Promise<void> => {
            const bridge = readBridge();
            if (bridge === undefined) {
                if (mountedRef.current) {
                    setPhase("error");
                    setErrorInfo({ rowId: INSTALL_ROWS[startIndex]?.id ?? "dirs", message: t("common.actionFailed") });
                }
                return;
            }
            runnerActiveRef.current = true;
            let latest: LocalServerState = observedRef.current;
            try {
                for (let index = startIndex; index < INSTALL_ROWS.length; index += 1) {
                    const row = INSTALL_ROWS[index];
                    if (row === undefined) {
                        break;
                    }
                    if (cancelledRef.current) {
                        await finishCancelled();
                        return;
                    }
                    activeRowRef.current = row.id;
                    updateRow(row.id, "active");
                    if (mountedRef.current) {
                        setActiveRow(row.id);
                    }
                    if (row.id === "start") {
                        let state: LocalServerState;
                        try {
                            state = await bridge.localStart();
                        } catch {
                            if (cancelledRef.current) {
                                await finishCancelled();
                                return;
                            }
                            updateRow(row.id, "error");
                            if (mountedRef.current) {
                                setActiveRow(null);
                                setErrorInfo({ rowId: row.id, message: t("common.actionFailed") });
                                setPhase("error");
                            }
                            return;
                        }
                        latest = copyState(state);
                        recordObserved(latest);
                        if (cancelledRef.current) {
                            await finishCancelled();
                            return;
                        }
                        if (state.status === "running") {
                            updateRow(row.id, "done");
                            continue;
                        }
                        const message = state.lastError?.trim() ?? "";
                        updateRow(row.id, "error");
                        if (mountedRef.current) {
                            setActiveRow(null);
                            setErrorInfo({
                                rowId: row.id,
                                message: message === "" ? t("common.actionFailed") : message,
                            });
                            setPhase("error");
                        }
                        return;
                    }
                    let skipped = false;
                    for (const step of row.provision) {
                        if (cancelledRef.current) {
                            await finishCancelled();
                            return;
                        }
                        let outcome: LocalStepOutcome;
                        try {
                            outcome = await bridge.localRunStep(step);
                        } catch {
                            if (cancelledRef.current) {
                                await finishCancelled();
                                return;
                            }
                            updateRow(row.id, "error");
                            if (mountedRef.current) {
                                setActiveRow(null);
                                setErrorInfo({ rowId: row.id, message: t("common.actionFailed") });
                                setPhase("error");
                            }
                            return;
                        }
                        latest = copyState(outcome.state);
                        recordObserved(latest);
                        if (outcome.cancelled || cancelledRef.current) {
                            await finishCancelled();
                            return;
                        }
                        if (!outcome.ok) {
                            const message =
                                outcome.error?.message.trim() || outcome.output.trim() || t("common.actionFailed");
                            updateRow(row.id, "error");
                            if (mountedRef.current) {
                                setActiveRow(null);
                                setErrorInfo({ rowId: row.id, message });
                                setPhase("error");
                            }
                            return;
                        }
                        if (outcome.skipped) {
                            skipped = true;
                        }
                    }
                    updateRow(row.id, skipped ? "skipped" : "done");
                }
                activeRowRef.current = null;
                if (mountedRef.current) {
                    setActiveRow(null);
                }
                completeRef.current(latest);
            } finally {
                runnerActiveRef.current = false;
            }
        },
        [finishCancelled, recordObserved, t, updateRow],
    );

    const runFromRef = useRef(runFrom);
    runFromRef.current = runFrom;

    useEffect(() => {
        mountedRef.current = true;
        if (!startedRef.current) {
            startedRef.current = true;
            const start = firstUnfinished(rowStatesRef.current);
            if (start === -1) {
                completeRef.current(localState);
            } else {
                void runFromRef.current(start);
            }
        }
        return () => {
            mountedRef.current = false;
        };
    }, [localState]);

    useEffect(() => {
        document.getElementById(TITLE_ID)?.focus();
    }, [phase]);

    useEffect(() => {
        if (phase !== "running") {
            return;
        }
        const bridge = readBridge();
        if (bridge === undefined) {
            return;
        }
        let active = true;
        const timer = window.setInterval(() => {
            bridge
                .localState()
                .then((state) => {
                    if (active && mountedRef.current) {
                        observedRef.current = copyState(state);
                        setObserved(state);
                    }
                })
                .catch(() => undefined);
        }, LOCAL_STATE_POLL_MS);
        return () => {
            active = false;
            window.clearInterval(timer);
        };
    }, [phase]);

    async function handleCancel(): Promise<void> {
        if (cancelling) {
            return;
        }
        cancelledRef.current = true;
        setCancelling(true);
        const bridge = readBridge();
        if (bridge !== undefined) {
            try {
                await bridge.localCancel();
            } catch {
                void 0;
            }
        }
        if (!runnerActiveRef.current) {
            await finishCancelled();
        }
    }

    function handleRetry(): void {
        if (cancelling) {
            return;
        }
        cancelledRef.current = false;
        setErrorInfo(null);
        setPhase("running");
        const start = firstUnfinished(rowStatesRef.current);
        if (start === -1) {
            completeRef.current(observed);
            return;
        }
        void runFrom(start);
    }

    function handleStartOver(): void {
        if (cancelling) {
            return;
        }
        cancelledRef.current = false;
        setErrorInfo(null);
        setPhase("running");
        const start = firstUnfinished(rowStatesRef.current);
        if (start === -1) {
            void runFrom(0);
            return;
        }
        void runFrom(start);
    }

    const rowLabel = useCallback(
        (spec: InstallSpec): string => t(spec.labelKey, { product: productName }),
        [t, productName],
    );

    if (phase === "cancelled") {
        return (
            <main className="setup-page">
                <section className="setup-card setup-card--cancelled" aria-labelledby={TITLE_ID}>
                    <div className="setup-top">
                        <SetupBrand t={t} />
                    </div>
                    <SetupHead
                        eyebrow={t("install.cancelledEyebrow")}
                        title={t("install.cancelledTitle")}
                        subtitle={t("install.cancelledBody")}
                        titleId={TITLE_ID}
                    />
                    <Banner tone="info">
                        {t("install.cancelledNotice", { product: productName })}
                    </Banner>
                    <div className="setup-actions setup-actions--spread">
                        <button
                            type="button"
                            className="setup-button setup-button--secondary"
                            onClick={onBackToWelcome}
                        >
                            {t("install.backWelcome")}
                        </button>
                        <button
                            type="button"
                            className="setup-button setup-button--primary"
                            onClick={handleStartOver}
                        >
                            {t("install.startOver")}
                        </button>
                    </div>
                </section>
            </main>
        );
    }

    const doneCount = INSTALL_ROWS.filter(
        (row) => rowStates[row.id] === "done" || rowStates[row.id] === "skipped",
    ).length;
    const progress = Math.round(((doneCount + (activeRow === null ? 0 : 0.5)) / INSTALL_ROWS.length) * 100);
    const failedSpec = errorInfo === null ? null : INSTALL_ROWS.find((row) => row.id === errorInfo.rowId) ?? null;
    const failedLabel = failedSpec === null ? "" : rowLabel(failedSpec);

    return (
        <main className="setup-page">
            <section
                className="setup-card setup-card--install"
                aria-labelledby={TITLE_ID}
                aria-busy={phase === "running" || undefined}
            >
                <div className="setup-top">
                    <SetupBrand t={t} />
                </div>
                {phase === "error" ? (
                    <SetupHead
                        eyebrow={t("install.pausedEyebrow")}
                        title={t("install.errorTitle", { step: failedLabel })}
                        subtitle={t("install.pausedSubtitle")}
                        titleId={TITLE_ID}
                    />
                ) : (
                    <SetupHead
                        eyebrow={t("install.eyebrow")}
                        title={t("install.title")}
                        subtitle={t("install.subtitle")}
                        titleId={TITLE_ID}
                    />
                )}
                <ol className="setup-install-list">
                    {INSTALL_ROWS.map((row) => {
                        const state = rowStates[row.id];
                        const status = state === "skipped" ? "done" : ROW_STATE_TO_STATUS[state];
                        let detail: string | undefined;
                        let detailTone: "success" | "danger" | "muted" | undefined;
                        if (state === "done") {
                            detail = t("install.stepDone");
                            detailTone = "success";
                        } else if (state === "skipped") {
                            detail = t("install.stepSkipped");
                            detailTone = "muted";
                        } else if (state === "error") {
                            detail = t("install.stepFailed");
                            detailTone = "danger";
                        }
                        return (
                            <InstallRow
                                key={row.id}
                                label={rowLabel(row)}
                                status={status}
                                detail={detail}
                                detailTone={detailTone}
                            />
                        );
                    })}
                </ol>
                {phase === "error" && errorInfo !== null && (
                    <div className="setup-error-details">
                        <p className="setup-error-details__title">{t("install.errorDetails")}</p>
                        <p className="setup-error-details__message">{errorInfo.message}</p>
                    </div>
                )}
                {phase === "running" && (
                    <div
                        className="setup-progress"
                        role="progressbar"
                        aria-label={t("install.progressLabel")}
                        aria-valuemin={0}
                        aria-valuemax={100}
                        aria-valuenow={progress}
                    >
                        <div className="setup-progress__fill" style={{ width: `${progress}%` }} />
                    </div>
                )}
                <div className="setup-actions setup-actions--spread">
                    <button
                        type="button"
                        className="setup-button setup-button--secondary"
                        onClick={() => {
                            void handleCancel();
                        }}
                        disabled={cancelling}
                    >
                        {t("setup.cancel")}
                    </button>
                    {phase === "error" && (
                        <button
                            type="button"
                            className="setup-button setup-button--primary"
                            onClick={handleRetry}
                            disabled={cancelling}
                        >
                            <Icon name="refresh" size={14} strokeWidth={1.7} />
                            {t("setup.retry")}
                        </button>
                    )}
                </div>
            </section>
        </main>
    );
}
