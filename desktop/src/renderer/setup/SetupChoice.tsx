import { useCallback, useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import type { ServerChoice } from "../../shared/bridge";
import type { Translator } from "../i18n";
import { readBridge } from "../useServerState";
import { Banner, OptionCard, SetupBrand, SetupHead } from "./components";
import type { IconName } from "./icons";
import { useEscape } from "./useEscape";

const TITLE_ID = "setup-choice-title";

const OPTIONS: readonly ServerChoice[] = ["local", "remote"];

const OPTION_ICONS: Record<ServerChoice, IconName> = {
    local: "laptop",
    remote: "cloud",
};

export function SetupChoice({
    t,
    productName,
    initialOption,
    canCancel,
}: {
    t: Translator;
    productName: string;
    initialOption: ServerChoice;
    canCancel: boolean;
}): ReactNode {
    const [selected, setSelected] = useState<ServerChoice>(initialOption);
    const [submitting, setSubmitting] = useState(false);
    const [cancelling, setCancelling] = useState(false);
    const [failed, setFailed] = useState(false);
    const optionRefs = useRef<Record<ServerChoice, HTMLButtonElement | null>>({ local: null, remote: null });
    const busy = submitting || cancelling;

    useEffect(() => {
        optionRefs.current[initialOption]?.focus();
    }, [initialOption]);

    const titleFor = useCallback(
        (option: ServerChoice): string =>
            option === "local"
                ? t("welcome.local.title")
                : t("welcome.remote.title"),
        [t],
    );

    const bodyFor = useCallback(
        (option: ServerChoice): string =>
            option === "local"
                ? t("welcome.local.body", { product: productName })
                : t("welcome.remote.body", { product: productName }),
        [t, productName],
    );

    async function handleContinue(): Promise<void> {
        if (busy) {
            return;
        }
        const bridge = readBridge();
        if (bridge === undefined) {
            setFailed(true);
            return;
        }
        setFailed(false);
        setSubmitting(true);
        try {
            await bridge.choose(selected);
        } catch {
            setFailed(true);
        } finally {
            setSubmitting(false);
        }
    }

    async function handleCancel(): Promise<void> {
        if (busy) {
            return;
        }
        const bridge = readBridge();
        if (bridge === undefined) {
            setFailed(true);
            return;
        }
        setFailed(false);
        setCancelling(true);
        try {
            await bridge.cancel("back");
        } catch {
            setFailed(true);
        } finally {
            setCancelling(false);
        }
    }

    function handleOptionKeyDown(event: KeyboardEvent<HTMLButtonElement>, option: ServerChoice): void {
        const index = OPTIONS.indexOf(option);
        let next: ServerChoice | null = null;
        if (event.key === "ArrowDown" || event.key === "ArrowRight") {
            next = OPTIONS[(index + 1) % OPTIONS.length] ?? null;
        } else if (event.key === "ArrowUp" || event.key === "ArrowLeft") {
            next = OPTIONS[(index - 1 + OPTIONS.length) % OPTIONS.length] ?? null;
        }
        if (next === null) {
            return;
        }
        event.preventDefault();
        setSelected(next);
        optionRefs.current[next]?.focus();
    }

    useEscape(canCancel && !busy, () => {
        void handleCancel();
    });

    const recommendedLabel = t("setup.recommended");

    return (
        <main className="setup-page">
            <section className="setup-card setup-card--welcome" aria-labelledby={TITLE_ID}>
                <div className="setup-top">
                    <SetupBrand t={t} />
                </div>
                <SetupHead
                    eyebrow={t("welcome.eyebrow")}
                    title={t("welcome.title", { product: productName })}
                    subtitle={t("welcome.subtitle", { product: productName })}
                    titleId={TITLE_ID}
                />
                {failed && (
                    <Banner tone="danger">
                        {t("common.actionFailed")}
                    </Banner>
                )}
                <div className="setup-options" role="radiogroup" aria-labelledby={TITLE_ID}>
                    {OPTIONS.map((option) => (
                        <OptionCard
                            key={option}
                            selected={selected === option}
                            recommended={option === "local"}
                            recommendedLabel={recommendedLabel}
                            icon={OPTION_ICONS[option]}
                            title={titleFor(option)}
                            body={bodyFor(option)}
                            onSelect={() => setSelected(option)}
                            onKeyDown={(event) => handleOptionKeyDown(event, option)}
                            tabIndex={selected === option ? 0 : -1}
                            buttonRef={(node) => {
                                optionRefs.current[option] = node;
                            }}
                        />
                    ))}
                </div>
                <p className="setup-hint">{t("welcome.hint")}</p>
                <div className={canCancel ? "setup-actions setup-actions--spread" : "setup-actions"}>
                    {canCancel && (
                        <button
                            type="button"
                            className="setup-button setup-button--secondary"
                            onClick={() => {
                                void handleCancel();
                            }}
                            disabled={busy}
                        >
                            {t("setup.back")}
                        </button>
                    )}
                    <button
                        type="button"
                        className="setup-button setup-button--primary setup-button--lg setup-button--block"
                        onClick={() => {
                            void handleContinue();
                        }}
                        disabled={busy}
                    >
                        {t("setup.continue")}
                    </button>
                </div>
            </section>
        </main>
    );
}
