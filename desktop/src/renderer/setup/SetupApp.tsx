import { useEffect, useMemo, useState, type ReactNode } from "react";
import type { LocalServerState, LocalSettingsSnapshot, ServerChoice } from "../../shared/bridge";
import { AlertIcon } from "../Brand";
import { createTranslator, resolveLocale } from "../i18n";
import { readBridge, useServerState } from "../useServerState";
import { initialWizardStep, type WizardStepId } from "./format";
import { SetupChoice } from "./SetupChoice";
import { SetupWizard } from "./SetupWizard";

type SetupExtras = {
    localState: LocalServerState;
    settings: LocalSettingsSnapshot;
};

export function SetupApp(): ReactNode {
    const serverState = useServerState();
    const ready = serverState.status === "ready" ? serverState.state : null;
    const locale = resolveLocale(ready?.locale);
    const t = useMemo(() => createTranslator(locale), [locale]);
    const [extras, setExtras] = useState<SetupExtras | null>(null);
    const [loadFailed, setLoadFailed] = useState(false);
    const [view, setView] = useState<"initial" | "choice" | "wizard">("initial");
    const [initialStep, setInitialStep] = useState<WizardStepId>("check");

    useEffect(() => {
        document.documentElement.lang = locale;
    }, [locale]);

    useEffect(() => {
        if (ready !== null) {
            document.title = t("setup.documentTitle", { product: ready.profile.productName });
        }
    }, [ready, t]);

    useEffect(() => {
        if (ready === null) {
            return;
        }
        const bridge = readBridge();
        if (bridge === undefined) {
            setLoadFailed(true);
            return;
        }
        let active = true;
        Promise.all([bridge.localState(), bridge.localSettingsGet()])
            .then(([localState, settings]) => {
                if (!active) {
                    return;
                }
                setExtras({ localState, settings });
                const showWizard = ready.local.serverKind === "local" && !ready.canCancel;
                setInitialStep(showWizard ? initialWizardStep(localState, settings) : "check");
                setView(showWizard ? "wizard" : "choice");
            })
            .catch(() => {
                if (active) {
                    setLoadFailed(true);
                }
            });
        return () => {
            active = false;
        };
    }, [ready]);

    if (serverState.status === "loading" || (ready !== null && extras === null && !loadFailed)) {
        return (
            <main className="setup-page">
                <section className="setup-card setup-card--status" aria-busy="true">
                    <p className="setup-subtitle" role="status" aria-live="polite">
                        {t("common.loading")}
                    </p>
                </section>
            </main>
        );
    }

    if (serverState.status === "unavailable" || ready === null || extras === null) {
        return (
            <main className="setup-page">
                <section className="setup-card setup-card--status">
                    <div className="setup-banner setup-banner--danger" role="alert">
                        <AlertIcon />
                        <span className="setup-banner__text">{t("common.loadError")}</span>
                    </div>
                </section>
            </main>
        );
    }

    if (view === "choice") {
        const initialOption: ServerChoice = ready.local.serverKind === "remote" ? "remote" : "local";
        return (
            <SetupChoice
                t={t}
                productName={ready.profile.productName}
                initialOption={initialOption}
                canCancel={ready.canCancel}
            />
        );
    }

    if (view === "wizard") {
        return (
            <SetupWizard
                t={t}
                ready={ready}
                localState={extras.localState}
                settings={extras.settings}
                initialStep={initialStep}
                onBackToWelcome={() => setView("choice")}
            />
        );
    }

    return (
        <main className="setup-page">
            <section className="setup-card setup-card--status" aria-busy="true">
                <p className="setup-subtitle" role="status" aria-live="polite">
                    {t("common.loading")}
                </p>
            </section>
        </main>
    );
}
