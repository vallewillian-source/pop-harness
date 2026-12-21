import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type {
    LocalServerState,
    LocalSettingsSnapshot,
    LocalSetupUpdate,
    LocalStepOutcome,
    ServerState,
} from "../../shared/bridge";
import { resolveLocale, type Translator } from "../i18n";
import { readBridge } from "../useServerState";
import {
    detectMemoryGb,
    detectPlatformLabel,
    initialDraft,
    type SetupDraft,
    type WizardStepId,
} from "./format";
import { AiStep, type AiTestState } from "./steps/AiStep";
import { CheckStep } from "./steps/CheckStep";
import { DoneStep } from "./steps/DoneStep";
import { InstallingStep } from "./steps/InstallingStep";
import { KnowledgeStep } from "./steps/KnowledgeStep";
import { OrgStep } from "./steps/OrgStep";

const STEP_TITLE_IDS: Record<WizardStepId, string> = {
    check: "setup-check-title",
    org: "setup-org-title",
    ai: "setup-ai-title",
    knowledge: "setup-knowledge-title",
    installing: "setup-install-title",
    done: "setup-done-title",
};

export function SetupWizard({
    t,
    ready,
    localState,
    settings,
    initialStep,
    onBackToWelcome,
}: {
    t: Translator;
    ready: ServerState;
    localState: LocalServerState;
    settings: LocalSettingsSnapshot;
    initialStep: WizardStepId;
    onBackToWelcome: () => void;
}): ReactNode {
    const productName = ready.profile.productName;
    const [step, setStep] = useState<WizardStepId>(initialStep);
    const [draft, setDraft] = useState<SetupDraft>(() =>
        initialDraft(settings, resolveLocale(ready.locale), t),
    );
    const [saving, setSaving] = useState(false);
    const [saveFailed, setSaveFailed] = useState(false);
    const [checkOutcome, setCheckOutcome] = useState<LocalStepOutcome | null>(null);
    const [checkRunning, setCheckRunning] = useState(false);
    const [checkFailed, setCheckFailed] = useState(false);
    const [aiTestState, setAiTestState] = useState<AiTestState>({ status: "idle" });
    const [doneState, setDoneState] = useState<LocalServerState | null>(null);
    const checkStartedRef = useRef(false);
    const aiTestSeqRef = useRef(0);
    const mountedRef = useRef(true);

    const platform = useMemo(
        () => detectPlatformLabel(typeof navigator === "undefined" ? "" : navigator.userAgent),
        [],
    );
    const memory = useMemo(() => detectMemoryGb(), []);

    useEffect(() => {
        mountedRef.current = true;
        return () => {
            mountedRef.current = false;
        };
    }, []);

    useEffect(() => {
        const heading = document.getElementById(STEP_TITLE_IDS[step]);
        heading?.focus();
    }, [step]);

    const runCheck = useCallback(async (): Promise<void> => {
        const bridge = readBridge();
        if (bridge === undefined) {
            setCheckFailed(true);
            return;
        }
        setCheckFailed(false);
        setCheckRunning(true);
        try {
            const outcome = await bridge.localCheck();
            if (!mountedRef.current) {
                return;
            }
            setCheckOutcome(outcome.cancelled ? null : outcome);
        } catch {
            if (mountedRef.current) {
                setCheckFailed(true);
            }
        } finally {
            if (mountedRef.current) {
                setCheckRunning(false);
            }
        }
    }, []);

    useEffect(() => {
        if (step !== "check" || checkStartedRef.current) {
            return;
        }
        checkStartedRef.current = true;
        void runCheck();
    }, [step, runCheck]);

    function updateDraft(patch: Partial<SetupDraft>): void {
        setDraft((current) => ({ ...current, ...patch }));
        setSaveFailed(false);
    }

    function resetAiTest(): void {
        aiTestSeqRef.current += 1;
        setAiTestState({ status: "idle" });
    }

    async function saveSetup(update: LocalSetupUpdate, nextStep: WizardStepId): Promise<void> {
        if (saving) {
            return;
        }
        const bridge = readBridge();
        if (bridge === undefined) {
            setSaveFailed(true);
            return;
        }
        setSaving(true);
        setSaveFailed(false);
        try {
            const result = await bridge.localSettingsSet({ setup: update });
            if (!mountedRef.current) {
                return;
            }
            if (result.ok) {
                setStep(nextStep);
            } else {
                setSaveFailed(true);
            }
        } catch {
            if (mountedRef.current) {
                setSaveFailed(true);
            }
        } finally {
            if (mountedRef.current) {
                setSaving(false);
            }
        }
    }

    function handleCheckRetry(): void {
        setCheckOutcome(null);
        void runCheck();
    }

    function handleCheckBack(): void {
        if (checkRunning) {
            const bridge = readBridge();
            if (bridge !== undefined) {
                void bridge.localCancel().catch(() => undefined);
            }
        }
        onBackToWelcome();
    }

    async function handleAiTest(): Promise<void> {
        const bridge = readBridge();
        if (bridge === undefined) {
            setAiTestState({ status: "failure" });
            return;
        }
        const model = draft.llmModel.trim();
        const key = draft.llmApiKey.trim() === "" ? null : draft.llmApiKey;
        const seq = aiTestSeqRef.current + 1;
        aiTestSeqRef.current = seq;
        setAiTestState({ status: "testing" });
        try {
            const result = await bridge.localTestLlm({
                urlBase: draft.llmUrlBase.trim(),
                model,
                apiKey: key,
            });
            if (!mountedRef.current || aiTestSeqRef.current !== seq) {
                return;
            }
            setAiTestState(result.ok ? { status: "success", model, ms: result.ms } : { status: "failure" });
        } catch {
            if (mountedRef.current && aiTestSeqRef.current === seq) {
                setAiTestState({ status: "failure" });
            }
        }
    }

    async function handleAiContinue(): Promise<void> {
        const update: LocalSetupUpdate = {
            llmUrlBase: draft.llmUrlBase.trim(),
            llmModel: draft.llmModel.trim(),
        };
        if (draft.llmApiKey.trim() !== "") {
            update.llmApiKey = draft.llmApiKey;
        }
        await saveSetup(update, "knowledge");
    }

    function handleConfigureLater(): void {
        setSaveFailed(false);
        setStep("knowledge");
    }

    function handleInstallComplete(state: LocalServerState): void {
        setDoneState(state);
        setStep("done");
    }

    switch (step) {
        case "check":
            return (
                <CheckStep
                    t={t}
                    platform={platform}
                    memory={memory}
                    outcome={checkOutcome}
                    running={checkRunning}
                    requestFailed={checkFailed}
                    onRetry={handleCheckRetry}
                    onBack={handleCheckBack}
                    onContinue={() => setStep("org")}
                />
            );
        case "org":
            return (
                <OrgStep
                    t={t}
                    name={draft.organizationName}
                    language={draft.defaultLocale}
                    onNameChange={(value) => updateDraft({ organizationName: value })}
                    onLanguageChange={(value) => updateDraft({ defaultLocale: value })}
                    onBack={() => {
                        setSaveFailed(false);
                        setStep("check");
                    }}
                    onContinue={() => {
                        void saveSetup(
                            {
                                organizationName: draft.organizationName.trim(),
                                defaultLocale: draft.defaultLocale,
                            },
                            "ai",
                        );
                    }}
                    saving={saving}
                    saveFailed={saveFailed}
                />
            );
        case "ai":
            return (
                <AiStep
                    t={t}
                    urlBase={draft.llmUrlBase}
                    model={draft.llmModel}
                    apiKey={draft.llmApiKey}
                    testState={aiTestState}
                    onUrlBaseChange={(value) => {
                        resetAiTest();
                        updateDraft({ llmUrlBase: value });
                    }}
                    onModelChange={(value) => {
                        resetAiTest();
                        updateDraft({ llmModel: value });
                    }}
                    onApiKeyChange={(value) => {
                        resetAiTest();
                        updateDraft({ llmApiKey: value });
                    }}
                    onTest={() => {
                        void handleAiTest();
                    }}
                    onConfigureLater={handleConfigureLater}
                    onBack={() => {
                        setSaveFailed(false);
                        setStep("org");
                    }}
                    onContinue={() => {
                        void handleAiContinue();
                    }}
                    saving={saving}
                    saveFailed={saveFailed}
                />
            );
        case "knowledge":
            return (
                <KnowledgeStep
                    t={t}
                    installModel={draft.installModel}
                    onInstallModelChange={(value) => updateDraft({ installModel: value })}
                    onBack={() => {
                        setSaveFailed(false);
                        setStep("ai");
                    }}
                    onStart={() => {
                        void saveSetup({ installModel: draft.installModel }, "installing");
                    }}
                    saving={saving}
                    saveFailed={saveFailed}
                />
            );
        case "installing":
            return (
                <InstallingStep
                    t={t}
                    productName={productName}
                    localState={localState}
                    onComplete={handleInstallComplete}
                    onBackToWelcome={onBackToWelcome}
                />
            );
        case "done":
            return (
                <DoneStep
                    t={t}
                    productName={productName}
                    port={doneState?.port ?? localState.port}
                    fallbackOrigin={ready.local.origin}
                    initialStartAtLogin={settings.startAtLogin}
                />
            );
    }
}
