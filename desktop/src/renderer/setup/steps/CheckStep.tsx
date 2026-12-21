import type { ReactNode } from "react";
import type { LocalStepOutcome } from "../../../shared/bridge";
import type { Translator } from "../../i18n";
import { Banner, CheckRow, SetupBrand, SetupHead, StepDots, type CheckRowStatus } from "../components";
import { Icon } from "../icons";
import { parsePortFromOutput, requiredGigabytesFromMessage } from "../format";
import { useEscape } from "../useEscape";

const TITLE_ID = "setup-check-title";

type CheckRowSpec = {
    id: string;
    label: string;
    detail: string;
    status: CheckRowStatus;
};

type FailureRow = "disk" | "port" | "dataDir" | "binary";

function failureRowFor(code: string): FailureRow {
    if (code === "insufficient_disk" || code === "disk_check_failed") {
        return "disk";
    }
    if (code === "no_free_port") {
        return "port";
    }
    if (code === "write_failed" || code === "data_folder_unwritable") {
        return "dataDir";
    }
    return "binary";
}

function failureDetail(t: Translator, outcome: LocalStepOutcome, row: FailureRow): string {
    const error = outcome.error;
    if (row === "disk") {
        const required = error === null ? null : requiredGigabytesFromMessage(error.message);
        return required === null ? t("check.diskFailUnknown") : t("check.diskFail", { required });
    }
    if (row === "port") {
        return t("check.portFail");
    }
    if (row === "dataDir") {
        return t("check.dataDirFail");
    }
    const message = error?.message.trim() ?? "";
    return message === "" ? t("check.binaryFail") : message;
}

export function buildCheckRows(
    t: Translator,
    outcome: LocalStepOutcome,
    platform: string,
    memory: number | null,
): CheckRowSpec[] {
    const ok = outcome.ok;
    const failureRow = ok ? null : failureRowFor(outcome.error?.code ?? "");
    const port = outcome.state.port ?? parsePortFromOutput(outcome.output);
    const version = outcome.state.version;
    const statusUnless = (row: FailureRow): CheckRowStatus => {
        if (ok) {
            return "ok";
        }
        return failureRow === row ? "fail" : "none";
    };
    const detailUnless = (row: FailureRow, okDetail: string): string => {
        if (ok) {
            return okDetail;
        }
        if (failureRow === row) {
            return failureDetail(t, outcome, row);
        }
        return t("check.notChecked");
    };
    const rows: CheckRowSpec[] = [
        {
            id: "os",
            label: t("check.os"),
            detail: t("check.osOk", { platform }),
            status: "ok",
        },
        {
            id: "disk",
            label: t("check.disk"),
            detail: detailUnless("disk", t("check.diskOk")),
            status: statusUnless("disk"),
        },
    ];
    if (memory !== null) {
        rows.push({
            id: "memory",
            label: t("check.memory"),
            detail: ok ? t("check.memoryOk", { memory }) : t("check.notChecked"),
            status: ok ? "ok" : "none",
        });
    }
    rows.push(
        {
            id: "port",
            label: port === null ? t("check.portLabel") : t("check.port", { port }),
            detail: detailUnless("port", t("check.portOk")),
            status: statusUnless("port"),
        },
        {
            id: "dataDir",
            label: t("check.dataDir"),
            detail: detailUnless("dataDir", t("check.dataDirOk")),
            status: statusUnless("dataDir"),
        },
        {
            id: "binary",
            label: t("check.binary"),
            detail: detailUnless("binary", t("check.binaryOk", { version: version ?? "—" })),
            status: statusUnless("binary"),
        },
    );
    return rows;
}

export function CheckStep({
    t,
    platform,
    memory,
    outcome,
    running,
    requestFailed,
    onRetry,
    onBack,
    onContinue,
}: {
    t: Translator;
    platform: string;
    memory: number | null;
    outcome: LocalStepOutcome | null;
    running: boolean;
    requestFailed: boolean;
    onRetry: () => void;
    onBack: () => void;
    onContinue: () => void;
}): ReactNode {
    const ok = outcome !== null && outcome.ok;
    const failed = outcome !== null && !outcome.ok;
    const rows = outcome !== null && !running ? buildCheckRows(t, outcome, platform, memory) : [];

    useEscape(true, onBack);

    return (
        <main className="setup-page">
            <section className="setup-card setup-card--check" aria-labelledby={TITLE_ID} aria-busy={running || undefined}>
                <div className="setup-top">
                    <SetupBrand t={t} />
                    <StepDots current={1} total={4} t={t} />
                </div>
                <SetupHead
                    eyebrow={t("check.eyebrow")}
                    title={t("check.title")}
                    subtitle={t("check.subtitle")}
                    titleId={TITLE_ID}
                />
                {requestFailed && (
                    <Banner tone="danger">
                        {t("common.actionFailed")}
                    </Banner>
                )}
                {running && (
                    <Banner tone="info" icon="loader">
                        {t("check.running")}
                    </Banner>
                )}
                {failed && (
                    <Banner tone="danger">
                        {t("check.failBanner")}
                    </Banner>
                )}
                {rows.length > 0 && (
                    <ul className="setup-check-list">
                        {rows.map((row) => (
                            <CheckRow key={row.id} label={row.label} detail={row.detail} status={row.status} />
                        ))}
                    </ul>
                )}
                <div className="setup-actions setup-actions--spread">
                    <button type="button" className="setup-button setup-button--secondary" onClick={onBack}>
                        {t("setup.back")}
                    </button>
                    {failed ? (
                        <button
                            type="button"
                            className="setup-button setup-button--primary"
                            onClick={onRetry}
                            disabled={running}
                        >
                            <Icon name="refresh" size={14} strokeWidth={1.7} />
                            {t("setup.retry")}
                        </button>
                    ) : (
                        <button
                            type="button"
                            className="setup-button setup-button--primary"
                            onClick={onContinue}
                            disabled={!ok || running}
                        >
                            {t("setup.continue")}
                        </button>
                    )}
                </div>
            </section>
        </main>
    );
}
