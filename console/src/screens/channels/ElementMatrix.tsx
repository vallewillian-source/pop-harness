import { useEffect, useMemo, useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import { createColumnHelper } from "@tanstack/react-table";
import {
    IconArrowLeft,
    IconLink,
    IconRefresh,
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaConfirmDialog,
    SofaEmptyState,
    SofaErrorState,
    SofaField,
    SofaInput,
    SofaModal,
    SofaSkeleton,
    SofaStatusIndicator,
    SofaTable,
    SofaTag,
    type SofaStatusTone,
} from "@sofacoding/sofa-ui";
import {
    linkMatrixSpace,
    unlinkMatrixSpace,
    updateMatrixModule,
    type Espaco,
    type MatrixState,
} from "../../api/matrix";
import type { Departamento } from "../../api/structure";
import { useMatrixOverview } from "../../components/channels/channelData";
import { useConsoleMode } from "../../components/shell/mode";
import { formatDate, formatTime } from "../../i18n/format";
import { useI18n } from "../../i18n";
import "../../styles/channels.css";

type Row = {
    department: Departamento;
    space: Espaco | null;
};

const column = createColumnHelper<Row>();

const SPACE_PATTERN = /^[#!][^\s:]+:[^\s:]+$/;

function failureText(failure: unknown, fallback: string): string {
    return failure instanceof Error && failure.message ? failure.message : fallback;
}

function connectionTone(state: MatrixState | null): SofaStatusTone {
    if (state === null || state.connected === null) return "muted";
    return state.connected ? "success" : "danger";
}

export function ElementMatrix() {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { translate: t } = useI18n();
    const { advanced, setMode } = useConsoleMode();
    const overview = useMatrixOverview(orgId);

    const [busy, setBusy] = useState(false);
    const [notice, setNotice] = useState("");
    const [error, setError] = useState("");
    const [confirmDisable, setConfirmDisable] = useState(false);
    const [pendingUnlink, setPendingUnlink] = useState<Row | null>(null);
    const [linkRow, setLinkRow] = useState<Row | null>(null);
    const [spaceValue, setSpaceValue] = useState("");
    const [linkError, setLinkError] = useState("");

    useEffect(() => {
        if (!advanced) setMode("advanced");
    }, [advanced, setMode]);

    const rows = useMemo<Row[]>(
        () =>
            overview.departments
                .filter((department) => department.status !== "archived")
                .map((department) => ({
                    department,
                    space:
                        overview.spaces.find(
                            (space) => space.department_id === department.id,
                        ) ?? null,
                })),
        [overview.departments, overview.spaces],
    );

    const state = overview.state;
    const enabled = state?.enabled === true;

    const toggle = async () => {
        if (state === null || busy) return;
        setBusy(true);
        setError("");
        setNotice("");
        try {
            const updated = await updateMatrixModule(orgId, !state.enabled, state.updated_at);
            overview.reload();
            setNotice(
                updated.enabled ? t("element.enabledNotice") : t("element.disabledNotice"),
            );
        } catch (failure) {
            setError(failureText(failure, t("element.toggleError")));
        } finally {
            setBusy(false);
        }
    };

    const createAuto = async (row: Row) => {
        if (busy) return;
        setBusy(true);
        setError("");
        setNotice("");
        try {
            await linkMatrixSpace(orgId, { department_id: row.department.id });
            overview.reload();
            setNotice(t("element.createdNotice"));
        } catch (failure) {
            setError(failureText(failure, t("element.linkError")));
        } finally {
            setBusy(false);
        }
    };

    const unlink = async () => {
        if (pendingUnlink === null || busy) return;
        setBusy(true);
        setError("");
        setNotice("");
        try {
            await unlinkMatrixSpace(orgId, pendingUnlink.department.id);
            setPendingUnlink(null);
            overview.reload();
            setNotice(t("element.unlinkedNotice"));
        } catch (failure) {
            setError(failureText(failure, t("element.unlinkError")));
        } finally {
            setBusy(false);
        }
    };

    const submitLink = async () => {
        if (linkRow === null || busy) return;
        const value = spaceValue.trim();
        if (value === "") {
            setLinkError(t("element.linkRequired"));
            return;
        }
        if (!SPACE_PATTERN.test(value)) {
            setLinkError(t("element.linkInvalid"));
            return;
        }
        setBusy(true);
        setLinkError("");
        try {
            await linkMatrixSpace(orgId, {
                department_id: linkRow.department.id,
                space: value,
            });
            overview.reload();
            setLinkRow(null);
            setSpaceValue("");
            setNotice(t("element.linkedNotice"));
        } catch (failure) {
            setLinkError(failureText(failure, t("element.linkError")));
        } finally {
            setBusy(false);
        }
    };

    if (overview.loading && state === null) {
        return (
            <div className="poph-ch poph-ch-element">
                <div className="poph-ch-el__header">
                    <SofaSkeleton width={180} height={14} />
                    <SofaSkeleton width={280} height={30} />
                    <SofaSkeleton width={380} height={16} />
                </div>
                <div className="poph-ch-el__indicators">
                    {[0, 1, 2, 3, 4].map((key) => (
                        <SofaCard key={key} padding="md" className="poph-ch-el__indicator">
                            <SofaSkeleton width={100} height={12} />
                            <SofaSkeleton width={70} height={18} />
                            <SofaSkeleton width={120} height={12} />
                        </SofaCard>
                    ))}
                </div>
                <SofaSkeleton width="100%" height={220} radius="14px" />
            </div>
        );
    }

    if (overview.error !== null || state === null) {
        return (
            <div className="poph-ch poph-ch-element">
                <SofaErrorState
                    title={t("element.loadError")}
                    details={failureText(overview.error, "")}
                    retry={{ label: t("channels.retry"), onClick: overview.reload }}
                />
            </div>
        );
    }

    const enabledAt =
        state.enabled_at !== null && state.enabled_at !== undefined
            ? new Date(state.enabled_at)
            : null;
    const sameDay =
        enabledAt !== null && enabledAt.toDateString() === new Date().toDateString();
    const since =
        enabledAt === null
            ? t("element.neverEnabled")
            : !enabled
              ? t("element.disabledSince", { date: formatDate(enabledAt) })
              : sameDay
                ? t("element.todayAt", { time: formatTime(enabledAt) })
                : t("element.since", { date: formatDate(enabledAt) });
    const cursor =
        state.backlog.messages === 0
            ? t("element.upToDate")
            : t("element.cursorOldest", {
                  duration: `${state.backlog.oldest_seconds}s`,
              });

    return (
        <div className="poph-ch poph-ch-element">
            <header className="poph-ch-el__header">
                <div className="poph-ch-el__texts">
                    <p className="poph-ch-el__eyebrow">{t("element.pageEyebrow")}</p>
                    <div className="poph-ch-el__titleline">
                        <h1 className="poph-ch-el__title">{t("element.pageTitle")}</h1>
                        <SofaStatusIndicator tone={enabled ? "success" : "muted"}>
                            {enabled ? t("element.moduleOn") : t("element.moduleOff")}
                        </SofaStatusIndicator>
                    </div>
                    <p className="poph-ch-el__description">{t("element.pageDescription")}</p>
                </div>
                <div className="poph-ch-el__actions">
                    <SofaButton
                        variant="subtle"
                        size="sm"
                        icon={<IconArrowLeft size={14} />}
                        onClick={() =>
                            navigate(`/orgs/${encodeURIComponent(orgId)}/channels`)
                        }
                    >
                        {t("element.backToChannels")}
                    </SofaButton>
                    <SofaButton
                        variant="secondary"
                        size="sm"
                        icon={<IconRefresh size={14} />}
                        onClick={overview.reload}
                    >
                        {t("element.refresh")}
                    </SofaButton>
                    <SofaButton
                        variant={enabled ? "danger" : "primary"}
                        size="sm"
                        loading={busy}
                        onClick={() => {
                            if (enabled) setConfirmDisable(true);
                            else void toggle();
                        }}
                    >
                        {enabled ? t("element.disableModule") : t("element.enableModule")}
                    </SofaButton>
                </div>
            </header>

            {notice !== "" && (
                <SofaBanner
                    tone="success"
                    title={notice}
                    dismissLabel={t("whatsapp.close")}
                    onDismiss={() => setNotice("")}
                />
            )}
            {error !== "" && (
                <SofaBanner
                    tone="danger"
                    title={error}
                    dismissLabel={t("whatsapp.close")}
                    onDismiss={() => setError("")}
                />
            )}

            <div className="poph-ch-el__indicators">
                <Indicator
                    label={t("element.moduleCard")}
                    tone={enabled ? "success" : "muted"}
                    value={enabled ? t("element.enabled") : t("element.disabled")}
                    detail={since}
                />
                <Indicator
                    label={t("element.synapseCard")}
                    tone={connectionTone(state)}
                    value={
                        state.connected === null
                            ? t("element.unknown")
                            : state.connected
                              ? t("element.connected")
                              : t("element.disconnected")
                    }
                    detail={
                        state.connected === null
                            ? t("element.notConfigured")
                            : state.connected
                              ? "matrix"
                              : t("element.synapseErrorTitle")
                    }
                />
                <Indicator
                    label={t("element.cursorCard")}
                    tone={state.backlog.messages === 0 ? "success" : "attention"}
                    value={t("element.messagesBehind", {
                        count: state.backlog.messages,
                    })}
                    detail={cursor}
                />
                <Indicator
                    label={t("element.failuresCard")}
                    tone={state.pending_failures === 0 ? "muted" : "attention"}
                    value={t("element.failures", { count: state.pending_failures })}
                    detail={t("element.retryQueue")}
                />
                <Indicator
                    label={t("element.lastFailureCard")}
                    tone={state.last_failure === null ? "muted" : "danger"}
                    value={state.last_failure ?? t("element.noRecentFailure")}
                    detail={
                        state.last_failure === null
                            ? t("element.operatingNormally")
                            : cursor
                    }
                />
            </div>

            {state.connected === false && (
                <SofaBanner tone="danger" title={t("element.synapseErrorTitle")}>
                    {t("element.synapseErrorText")}
                </SofaBanner>
            )}

            <SofaBanner tone="info" title={t("element.rulesTitle")}>
                {t("element.rulesText")}
            </SofaBanner>

            <SpacesTable
                rows={rows}
                enabled={enabled}
                busy={busy}
                onOpenTeam={() =>
                    navigate(`/orgs/${encodeURIComponent(orgId)}/structure`)
                }
                onLink={(row) => {
                    setLinkRow(row);
                    setSpaceValue(row.space?.alias ?? "");
                    setLinkError("");
                }}
                onCreate={(row) => void createAuto(row)}
                onUnlink={setPendingUnlink}
            />

            {overview.spacesError !== null && (
                <SofaBanner tone="danger" title={t("element.spacesError")}>
                    {failureText(overview.spacesError, "")}
                </SofaBanner>
            )}

            <SofaConfirmDialog
                open={confirmDisable}
                onOpenChange={setConfirmDisable}
                title={t("element.confirmDisableTitle")}
                description={t("element.confirmDisableText")}
                confirmLabel={t("element.confirmDisableAction")}
                cancelLabel={t("element.linkCancel")}
                closeLabel={t("element.confirmDisableClose")}
                tone="danger"
                loading={busy}
                onConfirm={() => {
                    setConfirmDisable(false);
                    void toggle();
                }}
            />

            <SofaConfirmDialog
                open={pendingUnlink !== null}
                onOpenChange={(open) => {
                    if (!open) setPendingUnlink(null);
                }}
                title={t("element.confirmUnlinkTitle", {
                    sector: pendingUnlink?.department.name ?? "",
                })}
                description={t("element.confirmUnlinkText")}
                confirmLabel={t("element.confirmUnlinkAction")}
                cancelLabel={t("element.linkCancel")}
                closeLabel={t("element.confirmUnlinkClose")}
                loading={busy}
                onConfirm={() => void unlink()}
            />

            <SofaModalLink
                row={linkRow}
                value={spaceValue}
                error={linkError}
                busy={busy}
                onChange={setSpaceValue}
                onClose={() => {
                    setLinkRow(null);
                    setLinkError("");
                }}
                onSubmit={() => void submitLink()}
            />
        </div>
    );
}

function Indicator({
    label,
    value,
    detail,
    tone,
}: {
    label: string;
    value: string;
    detail: string;
    tone: SofaStatusTone;
}) {
    return (
        <SofaCard padding="md" className="poph-ch-el__indicator">
            <p className="poph-ch-el__indicator-label">{label}</p>
            <SofaStatusIndicator tone={tone}>{value}</SofaStatusIndicator>
            <p className="poph-ch-el__indicator-detail">{detail}</p>
        </SofaCard>
    );
}

function SpacesTable({
    rows,
    enabled,
    busy,
    onOpenTeam,
    onLink,
    onCreate,
    onUnlink,
}: {
    rows: Row[];
    enabled: boolean;
    busy: boolean;
    onOpenTeam: () => void;
    onLink: (row: Row) => void;
    onCreate: (row: Row) => void;
    onUnlink: (row: Row) => void;
}) {
    const { translate: t } = useI18n();
    const columns = useMemo(
        () => [
            column.accessor((row) => row.department.name, {
                id: "sector",
                header: t("element.columnSector"),
                size: 220,
                cell: (info) => (
                    <span className="poph-ch-el__sector">{info.getValue()}</span>
                ),
            }),
            column.accessor((row) => row.space?.alias ?? "", {
                id: "space",
                header: t("element.columnSpace"),
                size: 330,
                cell: (info) => {
                    const space = info.row.original.space;
                    if (space === null) {
                        return (
                            <span className="poph-ch-el__space">
                                <span className="poph-ch-el__alias">—</span>
                                <span className="poph-ch-el__room">
                                    {t("element.noSpace")}
                                </span>
                            </span>
                        );
                    }
                    return (
                        <span className="poph-ch-el__space">
                            <span className="poph-ch-el__alias">{space.alias}</span>
                            <span className="poph-ch-el__room">{space.space_room_id}</span>
                        </span>
                    );
                },
            }),
            column.accessor((row) => row.space?.origin ?? "", {
                id: "origin",
                header: t("element.columnOrigin"),
                size: 140,
                cell: (info) => {
                    const origin = info.getValue();
                    if (origin === "") {
                        return <SofaTag tier="quiet">{t("element.originNone")}</SofaTag>;
                    }
                    return (
                        <SofaTag tier="default">
                            {origin === "auto"
                                ? t("element.originAuto")
                                : t("element.originLinked")}
                        </SofaTag>
                    );
                },
            }),
            column.accessor((row) => row.space !== null, {
                id: "status",
                header: t("element.columnStatus"),
                size: 156,
                cell: (info) => (
                    <SofaStatusIndicator tone={info.getValue() ? "success" : "muted"}>
                        {info.getValue()
                            ? t("element.statusMirroring")
                            : t("element.statusNoLink")}
                    </SofaStatusIndicator>
                ),
            }),
            column.display({
                id: "actions",
                header: t("element.columnActions"),
                size: 290,
                cell: (info) => {
                    const row = info.row.original;
                    return (
                        <div className="poph-ch-el__row-actions">
                            {row.space !== null ? (
                                <SofaButton
                                    variant="subtle"
                                    size="sm"
                                    disabled={busy}
                                    onClick={() => onUnlink(row)}
                                >
                                    {t("element.disconnect")}
                                </SofaButton>
                            ) : (
                                <>
                                    <SofaButton
                                        variant="secondary"
                                        size="sm"
                                        disabled={!enabled || busy}
                                        onClick={() => onCreate(row)}
                                    >
                                        {t("element.createAuto")}
                                    </SofaButton>
                                    <SofaButton
                                        variant="primary"
                                        size="sm"
                                        disabled={!enabled || busy}
                                        onClick={() => onLink(row)}
                                    >
                                        {t("element.linkExisting")}
                                    </SofaButton>
                                </>
                            )}
                        </div>
                    );
                },
            }),
        ],
        [busy, enabled, onLink, onCreate, onOpenTeam, onUnlink, t],
    );

    return (
        <SofaTable
            className="poph-ch-el__table"
            label={t("element.spacesTitle")}
            columns={columns}
            data={rows}
            getRowId={(row) => row.department.id}
            empty={
                <SofaEmptyState
                    icon={<IconLink size={18} />}
                    title={t("element.noDepartmentsTitle")}
                    description={t("element.noDepartmentsText")}
                    action={
                        <SofaButton variant="secondary" onClick={onOpenTeam}>
                            {t("element.goToTeam")}
                        </SofaButton>
                    }
                />
            }
        />
    );
}

function SofaModalLink({
    row,
    value,
    error,
    busy,
    onChange,
    onClose,
    onSubmit,
}: {
    row: Row | null;
    value: string;
    error: string;
    busy: boolean;
    onChange: (value: string) => void;
    onClose: () => void;
    onSubmit: () => void;
}) {
    const { translate: t } = useI18n();
    return (
        <SofaModal
            open={row !== null}
            onOpenChange={(open) => {
                if (!open) onClose();
            }}
            title={t("element.linkTitle", { sector: row?.department.name ?? "" })}
            description={t("element.linkDescription")}
            closeLabel={t("element.linkClose")}
            size="sm"
            footer={
                <>
                    <SofaButton variant="secondary" onClick={onClose}>
                        {t("element.linkCancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        icon={<IconLink size={14} />}
                        loading={busy}
                        onClick={onSubmit}
                    >
                        {t("element.linkAction")}
                    </SofaButton>
                </>
            }
        >
            <div className="poph-ch-el__link">
                <SofaField
                    label={t("element.linkField")}
                    hint={t("element.linkHint")}
                    error={error === "" ? undefined : error}
                    required
                >
                    {(control) => (
                        <SofaInput
                            {...control}
                            value={value}
                            spellCheck={false}
                            placeholder="#alias:servidor ou !id:servidor"
                            onChange={(event) => onChange(event.target.value)}
                        />
                    )}
                </SofaField>
                <SofaBanner tone="info" title={t("element.linkInfo")} />
            </div>
        </SofaModal>
    );
}
