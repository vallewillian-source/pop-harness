import { useEffect, useRef, useState, type ReactNode } from "react";
import type { Translator } from "../../i18n";
import { readBridge } from "../../useServerState";
import { Banner, SetupBrand, SetupHead } from "../components";
import { serverAddress } from "../format";

const TITLE_ID = "setup-done-title";

export function DoneStep({
    t,
    productName,
    port,
    fallbackOrigin,
    initialStartAtLogin,
}: {
    t: Translator;
    productName: string;
    port: number | null;
    fallbackOrigin: string | null;
    initialStartAtLogin: boolean;
}): ReactNode {
    const [startAtLogin, setStartAtLogin] = useState(true);
    const [savingPreference, setSavingPreference] = useState(false);
    const [opening, setOpening] = useState(false);
    const [failed, setFailed] = useState(false);
    const defaultSavedRef = useRef(false);
    const lastSavedRef = useRef(initialStartAtLogin);
    const address = serverAddress(port, fallbackOrigin);

    useEffect(() => {
        if (defaultSavedRef.current) {
            return;
        }
        defaultSavedRef.current = true;
        if (lastSavedRef.current) {
            return;
        }
        const bridge = readBridge();
        if (bridge === undefined) {
            return;
        }
        bridge
            .localSettingsSet({ startAtLogin: true })
            .then((result) => {
                if (result.ok) {
                    lastSavedRef.current = true;
                }
            })
            .catch(() => undefined);
    }, []);

    async function handleToggle(): Promise<void> {
        if (savingPreference || opening) {
            return;
        }
        const next = !startAtLogin;
        setStartAtLogin(next);
        setSavingPreference(true);
        setFailed(false);
        const bridge = readBridge();
        if (bridge === undefined) {
            setStartAtLogin(!next);
            setFailed(true);
            setSavingPreference(false);
            return;
        }
        try {
            const result = await bridge.localSettingsSet({ startAtLogin: next });
            if (result.ok) {
                lastSavedRef.current = next;
            } else {
                setStartAtLogin(!next);
                setFailed(true);
            }
        } catch {
            setStartAtLogin(!next);
            setFailed(true);
        } finally {
            setSavingPreference(false);
        }
    }

    async function handleOpenConsole(): Promise<void> {
        if (opening || savingPreference) {
            return;
        }
        setOpening(true);
        setFailed(false);
        const bridge = readBridge();
        if (bridge === undefined) {
            setFailed(true);
            setOpening(false);
            return;
        }
        try {
            if (!lastSavedRef.current) {
                const saved = await bridge.localSettingsSet({ startAtLogin });
                if (!saved.ok) {
                    setFailed(true);
                    return;
                }
                lastSavedRef.current = true;
            }
            await bridge.choose("local");
        } catch {
            setFailed(true);
        } finally {
            setOpening(false);
        }
    }

    return (
        <main className="setup-page">
            <section className="setup-card setup-card--done" aria-labelledby={TITLE_ID}>
                <div className="setup-top">
                    <SetupBrand t={t} />
                </div>
                <SetupHead
                    eyebrow={t("done.eyebrow")}
                    title={t("done.title")}
                    subtitle={t("done.subtitle")}
                    titleId={TITLE_ID}
                />
                {failed && (
                    <Banner tone="danger">
                        {t("common.actionFailed")}
                    </Banner>
                )}
                <div className="setup-address">
                    <div className="setup-address__col">
                        <span className="setup-address__label">{t("done.addressLabel")}</span>
                        <span className="setup-address__value">{address ?? "—"}</span>
                    </div>
                    <span className="setup-status">
                        <span className="setup-status__dot" aria-hidden="true" />
                        {t("done.running")}
                    </span>
                </div>
                <label className="setup-checkbox-row">
                    <input
                        type="checkbox"
                        className="setup-checkbox"
                        checked={startAtLogin}
                        disabled={savingPreference || opening}
                        onChange={() => {
                            void handleToggle();
                        }}
                    />
                    <span>{t("done.startAtLogin", { product: productName })}</span>
                </label>
                <div className="setup-actions">
                    <button
                        type="button"
                        className="setup-button setup-button--primary setup-button--lg setup-button--block"
                        onClick={() => {
                            void handleOpenConsole();
                        }}
                        disabled={opening || savingPreference}
                    >
                        {t("done.openConsole")}
                    </button>
                </div>
            </section>
        </main>
    );
}
