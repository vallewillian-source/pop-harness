import { useEffect, useMemo, useState, type ReactNode } from "react";
import type { LocalServerState, LocalSettingsSnapshot } from "../../shared/bridge";
import { AlertIcon } from "../Brand";
import { createTranslator, resolveLocale } from "../i18n";
import { readBridge, useServerState } from "../useServerState";
import { LocalServerPage } from "./LocalServerPage";

type LocalExtras = {
    local: LocalServerState;
    settings: LocalSettingsSnapshot;
};

export function LocalServerApp(): ReactNode {
    const serverState = useServerState();
    const ready = serverState.status === "ready" ? serverState.state : null;
    const locale = resolveLocale(ready?.locale);
    const t = useMemo(() => createTranslator(locale), [locale]);
    const [extras, setExtras] = useState<LocalExtras | null>(null);
    const [loadFailed, setLoadFailed] = useState(false);

    useEffect(() => {
        document.documentElement.lang = locale;
    }, [locale]);

    useEffect(() => {
        if (ready !== null) {
            document.title = t("local.documentTitle", { product: ready.profile.productName });
        }
    }, [ready, t]);

    useEffect(() => {
        if (ready === null) {
            return;
        }
        const bridge = readBridge();
        if (
            bridge === undefined ||
            typeof bridge.localState !== "function" ||
            typeof bridge.localSettingsGet !== "function"
        ) {
            setLoadFailed(true);
            return;
        }
        let active = true;
        Promise.all([bridge.localState(), bridge.localSettingsGet()])
            .then(([local, settings]) => {
                if (active) {
                    setExtras({ local, settings });
                }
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
            <main className="local-page">
                <section className="local-card" aria-busy="true">
                    <p className="local-card__subtitle" role="status" aria-live="polite">
                        {t("common.loading")}
                    </p>
                </section>
            </main>
        );
    }

    if (serverState.status === "unavailable" || ready === null || extras === null) {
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

    return (
        <LocalServerPage
            t={t}
            fallbackOrigin={ready.local.origin}
            initialLocal={extras.local}
            initialSettings={extras.settings}
        />
    );
}
