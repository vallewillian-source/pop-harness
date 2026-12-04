import { useCallback, useState } from "react";
import { useParams } from "react-router-dom";
import {
    IconCopy,
    IconRefresh,
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaConfirmDialog,
    SofaDrawer,
    SofaErrorState,
    SofaMetricCard,
    SofaSkeleton,
    SofaSpinner,
    SofaStatusIndicator,
    SofaTag,
} from "@sofacoding/sofa-ui";
import {
    fetchPlugin,
    manifestSummary,
    reloadCluster,
    type ClusterMapSummary,
    type PluginItem,
    type ReloadReport,
} from "../../api/operation";
import type { PluginManifest } from "../../api/integrations";
import { useI18n } from "../../i18n";
import { formatNumber } from "../../i18n/format";
import { useSession } from "../../session/Session";
import {
    formatDatabaseVersion,
    formatUptime,
    healthOf,
    memoryOr,
    messageFailure,
    numberOr,
    pluginFailure,
    failureReload,
    useDiagnosticsData,
    type FailureReload,
} from "../../components/diagnostics/diagnosticsData";
import "../../styles/diagnostics.css";

function listOrNone(items: string[]): string {
    return items.length > 0 ? items.join(", ") : "—";
}

function modeText(summary: ClusterMapSummary, cluster: string, single: string): string {
    return summary.mode === "cluster" ? cluster : single;
}

function printScreen(snapshot: string): string {
    if (!snapshot) return "—";
    return snapshot.length > 12 ? `${snapshot.slice(0, 12)}…` : snapshot;
}

function ClusterFailure({
    failure,
    onRetry,
}: {
    failure: FailureReload;
    onRetry: () => void;
}) {
    const { translate: t } = useI18n();
    if (failure.type === "invalid") {
        return (
            <SofaBanner tone="danger" title={t("operation.clusterInvalidTitle")}>
                <p className="poph-dg-line">{t("operation.clusterInvalidText")}</p>
                {failure.file !== null && (
                    <p className="poph-dg-mono">{failure.file}</p>
                )}
                <ul className="poph-dg-list">
                    {failure.problems.map((problem) => (
                        <li key={problem}>{problem}</li>
                    ))}
                </ul>
            </SofaBanner>
        );
    }
    if (failure.type === "forbidden") {
        return (
            <SofaBanner tone="danger" title={t("operation.clusterForbiddenTitle")}>
                {t("operation.clusterForbiddenText")}
            </SofaBanner>
        );
    }
    return (
        <SofaBanner
            tone="danger"
            title={t("diagnostics.clusterFailureTitle")}
            action={
                <SofaButton variant="secondary" size="sm" onClick={onRetry}>
                    {t("operation.retry")}
                </SofaButton>
            }
        >
            {failure.type === "offline"
                ? t("operation.clusterNetworkUnknown")
                : messageFailure(failure.error, t("operation.whatClusterReload"))}
        </SofaBanner>
    );
}

function ClusterReport({ report }: { report: ReloadReport }) {
    const { translate: t } = useI18n();
    const rows: Array<{ label: string; before: string; after: string }> = [
        {
            label: t("operation.mapMode"),
            before: modeText(report.before, t("operation.mapModeCluster"), t("operation.mapModeSingle")),
            after: modeText(report.after, t("operation.mapModeCluster"), t("operation.mapModeSingle")),
        },
        {
            label: t("operation.mapThisInstance"),
            before: report.before.localInstance || t("operation.mapNotDefined"),
            after: report.after.localInstance || t("operation.mapNotDefined"),
        },
        {
            label: t("operation.mapDefaultInstance"),
            before: report.before.instanceDefault ?? t("operation.mapNone"),
            after: report.after.instanceDefault ?? t("operation.mapNone"),
        },
        {
            label: t("operation.mapDeclaredInstances"),
            before: listOrNone(report.before.instances.map((item) => item.id)),
            after: listOrNone(report.after.instances.map((item) => item.id)),
        },
        {
            label: t("operation.mapRoutedOrgs"),
            before: formatNumber(report.before.quantityOrgs),
            after: formatNumber(report.after.quantityOrgs),
        },
        {
            label: t("operation.mapSharedSecret"),
            before: report.before.secretConfigured
                ? t("operation.mapConfigured")
                : t("operation.mapNotConfigured"),
            after: report.after.secretConfigured
                ? t("operation.mapConfigured")
                : t("operation.mapNotConfigured"),
        },
        {
            label: t("operation.mapFingerprint"),
            before: printScreen(report.printBefore),
            after: printScreen(report.printAfter),
        },
    ];

    return (
        <div className="poph-dg-cluster__report">
            <SofaBanner
                tone={report.changed ? "success" : "info"}
                title={
                    report.changed
                        ? t("operation.clusterChangedTitle")
                        : t("operation.clusterUnchangedTitle")
                }
            >
                {report.changed
                    ? t("operation.clusterChangedText")
                    : t("operation.clusterUnchangedText")}
            </SofaBanner>
            {report.after.mode === "single_instance" && (
                <p className="poph-dg-muted">{t("operation.clusterSingleInstance")}</p>
            )}
            <div className="poph-dg-diff">
                <div className="poph-dg-diff__head">
                    <span>{t("operation.mapColumnItem")}</span>
                    <span>{t("operation.mapColumnBefore")}</span>
                    <span>{t("operation.mapColumnAfter")}</span>
                </div>
                {rows.map((row) => (
                    <div className="poph-dg-diff__row" key={row.label}>
                        <span className="poph-dg-diff__label">{row.label}</span>
                        <span>{row.before}</span>
                        <span>{row.after}</span>
                    </div>
                ))}
            </div>
            <div className="poph-dg-cluster__lists">
                <p className="poph-dg-line">
                    {t("diagnostics.clusterAdded", {
                        list:
                            report.instancesAdded.length > 0
                                ? report.instancesAdded.join(", ")
                                : t("diagnostics.clusterNone"),
                    })}
                </p>
                <p className="poph-dg-line">
                    {t("diagnostics.clusterRemoved", {
                        list:
                            report.instancesRemoved.length > 0
                                ? report.instancesRemoved.join(", ")
                                : t("diagnostics.clusterNone"),
                    })}
                </p>
                {report.orgsChanged.length > 0 ? (
                    <>
                        <p className="poph-dg-line">{t("diagnostics.clusterOrgsChanged")}</p>
                        <ul className="poph-dg-list">
                            {report.orgsChanged.map((change) => (
                                <li key={change.org}>
                                    {t("diagnostics.clusterOrgChange", {
                                        org: change.org,
                                        from: change.from ?? t("diagnostics.clusterNoDestination"),
                                        to: change.to ?? t("diagnostics.clusterNoDestination"),
                                    })}
                                </li>
                            ))}
                        </ul>
                    </>
                ) : (
                    <p className="poph-dg-muted">{t("operation.clusterNoOrgChanged")}</p>
                )}
            </div>
        </div>
    );
}

function PluginRow({
    item,
    onOpen,
}: {
    item: PluginItem;
    onOpen: () => void;
}) {
    const { translate: t } = useI18n();
    const available = item.situation === "ok";
    return (
        <li className="poph-dg-plugin">
            <div className="poph-dg-plugin__texts">
                <span className="poph-dg-plugin__name">
                    {item.name ?? item.kind}
                </span>
                <span className="poph-dg-plugin__meta">
                    <SofaTag tier="quiet">{item.kind}</SofaTag>
                    {available && item.version !== undefined && (
                        <span>{t("operation.pluginVersionSuffix", { version: item.version })}</span>
                    )}
                    {!available && item.message !== undefined && (
                        <span>{item.message.replace(/`/g, "")}</span>
                    )}
                </span>
            </div>
            <SofaStatusIndicator tone={available ? "success" : "muted"}>
                {available
                    ? t("operation.pluginOnline")
                    : t("operation.pluginUnavailable")}
            </SofaStatusIndicator>
            {available && (
                <SofaButton variant="secondary" size="sm" onClick={onOpen}>
                    {t("operation.pluginDetails")}
                </SofaButton>
            )}
        </li>
    );
}

export function DiagnosticsScreen() {
    const { orgId = "" } = useParams();
    const { translate: t, formatTime } = useI18n();
    const { session } = useSession();
    const { health, metrics, plugins, updatedAt, refresh } = useDiagnosticsData(orgId);

    const [notice, setNotice] = useState<string | null>(null);
    const [pluginOpen, setPluginOpen] = useState(false);
    const [pluginKind, setPluginKind] = useState("");
    const [pluginLoading, setPluginLoading] = useState(false);
    const [pluginManifest, setPluginManifest] = useState<PluginManifest | null>(null);
    const [pluginError, setPluginError] = useState<unknown | null>(null);
    const [clusterConfirm, setClusterConfirm] = useState(false);
    const [clusterBusy, setClusterBusy] = useState(false);
    const [clusterReport, setClusterReport] = useState<ReloadReport | null>(null);
    const [clusterFailure, setClusterFailure] = useState<FailureReload | null>(null);

    const orgName = session?.orgs.find((org) => org.id === orgId)?.name ?? "";
    const healthData = healthOf(health);
    const m = metrics.data;
    const healthOk = health.data?.situation === "ok";
    const firstLoad =
        health.loading && health.data === null &&
        metrics.loading && metrics.data === null &&
        plugins.loading && plugins.data === null;
    const everythingFailed =
        health.error !== null && health.data === null &&
        metrics.error !== null && metrics.data === null &&
        plugins.error !== null && plugins.data === null;

    const copyText = useCallback(async (text: string, success: string) => {
        try {
            if (navigator.clipboard?.writeText === undefined) throw new Error("clipboard");
            await navigator.clipboard.writeText(text);
            setNotice(success);
        } catch {
            setNotice(t("diagnostics.copyFailed"));
        }
    }, [t]);

    const copyDiagnosis = () => {
        const lines = [
            `${t("diagnostics.pageTitle")} — ${orgName}`,
            updatedAt === null ? "" : t("operation.updatedAt", { time: formatTime(updatedAt) }),
            "",
            `${t("operation.propertyStatus")}: ${
                healthData === null
                    ? t("diagnostics.checkOffline")
                    : healthOk
                      ? t("operation.statusOnline")
                      : t("operation.statusDegraded")
            }`,
            healthData === null
                ? ""
                : `${t("operation.propertyServerVersion")}: ${healthData.version} · ${t("operation.propertyUptime")}: ${formatUptime(healthData.uptime_seconds)}`,
            healthData === null
                ? ""
                : `${t("operation.propertyChatDatabase")}: ${formatDatabaseVersion(healthData.databases.harness)} · ${t("operation.propertySearchDatabase")}: ${formatDatabaseVersion(healthData.databases.rag)}`,
            "",
            `${t("operation.metricQueueTurns")}: ${numberOr(m?.queueTurns)}`,
            `${t("operation.metricOutbox")}: ${numberOr(m?.queueOutput)}`,
            `${t("operation.metricActiveConversations")}: ${numberOr(m?.activeConversations)}`,
            `${t("operation.metricLoadedAgents")}: ${numberOr(m?.agentsLoaded)}`,
            `${t("operation.metricProcessMemory")}: ${memoryOr(m?.processMemory)}`,
            `${t("operation.metricChatDatabaseSize")}: ${memoryOr(m?.mainDatabase)}`,
            `${t("operation.metricSearchDatabaseSize")}: ${memoryOr(m?.databaseSearch)}`,
            `${t("operation.metricLlmCalls")}: ${t("operation.valueWithErrors", { value: numberOr(m?.callsLlm), errors: numberOr(m?.errorsLlm) })}`,
            `${t("operation.metricJevCalls")}: ${t("operation.valueWithErrors", { value: numberOr(m?.callsJev), errors: numberOr(m?.errorsJev) })}`,
            `${t("operation.metricEvolutionCalls")}: ${t("operation.valueWithErrors", { value: numberOr(m?.callsEvolution), errors: numberOr(m?.errorsEvolution) })}`,
            `${t("operation.metricTokens")}: ${numberOr(m?.tokens)}`,
        ].filter((line) => line !== "");
        void copyText(lines.join("\n"), t("diagnostics.copied"));
    };

    async function openPlugin(kind: string) {
        setPluginKind(kind);
        setPluginOpen(true);
        setPluginLoading(true);
        setPluginManifest(null);
        setPluginError(null);
        try {
            setPluginManifest(await fetchPlugin(orgId, kind));
        } catch (failure) {
            setPluginError(failure);
        } finally {
            setPluginLoading(false);
        }
    }

    async function reloadMap() {
        setClusterConfirm(false);
        setClusterBusy(true);
        setClusterFailure(null);
        try {
            setClusterReport(await reloadCluster());
        } catch (failure) {
            setClusterFailure(failureReload(failure));
        } finally {
            setClusterBusy(false);
        }
    }

    const metricCards = [
        {
            label: t("operation.metricQueueTurns"),
            value: numberOr(m?.queueTurns),
            hint: t("operation.subtitleNow"),
        },
        {
            label: t("operation.metricOutbox"),
            value: numberOr(m?.queueOutput),
            hint: t("operation.subtitleNow"),
        },
        {
            label: t("operation.metricActiveConversations"),
            value: numberOr(m?.activeConversations),
            hint: t("operation.subtitleNow"),
        },
        {
            label: t("operation.metricLoadedAgents"),
            value: numberOr(m?.agentsLoaded),
            hint: t("operation.subtitleNow"),
        },
        {
            label: t("operation.metricProcessMemory"),
            value: memoryOr(m?.processMemory),
            hint: t("operation.subtitleNow"),
        },
        {
            label: t("operation.metricChatDatabaseSize"),
            value: memoryOr(m?.mainDatabase),
            hint: t("diagnostics.metricDatabaseHint", {
                chat: memoryOr(m?.mainDatabase),
                search: memoryOr(m?.databaseSearch),
            }),
        },
    ];

    const summaryCards = [
        {
            id: "server",
            label: t("diagnostics.checkServer"),
            tone: health.error !== null && healthData === null ? "danger" : healthOk ? "success" : "attention",
            status:
                healthData === null
                    ? t("diagnostics.checkOffline")
                    : healthOk
                      ? t("diagnostics.checkOk")
                      : t("diagnostics.checkDegraded"),
            value:
                healthData === null
                    ? "—"
                    : `v${healthData.version}`,
            detail:
                healthData === null
                    ? ""
                    : t("operation.propertyUptime") +
                      ": " +
                      formatUptime(healthData.uptime_seconds),
        },
        {
            id: "service",
            label: t("diagnostics.checkService"),
            tone: (m?.activeConversations ?? 0) > 0 ? "success" : "muted",
            status:
                (m?.activeConversations ?? 0) > 0
                    ? t("diagnostics.checkOk")
                    : t("diagnostics.checkIdle"),
            value: t("diagnostics.serviceDetail", {
                count: numberOr(m?.activeConversations),
            }),
            detail: t("diagnostics.queueDetail", {
                count: numberOr(m?.queueTurns),
            }),
        },
        {
            id: "ai",
            label: t("diagnostics.checkAi"),
            tone: (m?.errorsLlm ?? 0) > 0 ? "attention" : (m?.callsLlm ?? 0) > 0 ? "success" : "muted",
            status:
                (m?.errorsLlm ?? 0) > 0
                    ? t("diagnostics.checkAttention")
                    : (m?.callsLlm ?? 0) > 0
                      ? t("diagnostics.checkOk")
                      : t("diagnostics.checkIdle"),
            value: t("diagnostics.aiDetail", {
                calls: numberOr(m?.callsLlm),
                errors: numberOr(m?.errorsLlm),
            }),
            detail: t("operation.metricLlmCalls"),
        },
        {
            id: "channels",
            label: t("diagnostics.checkChannels"),
            tone:
                (m?.errorsEvolution ?? 0) > 0
                    ? "attention"
                    : (m?.callsEvolution ?? 0) > 0
                      ? "success"
                      : "muted",
            status:
                (m?.errorsEvolution ?? 0) > 0
                    ? t("diagnostics.checkAttention")
                    : (m?.callsEvolution ?? 0) > 0
                      ? t("diagnostics.checkOk")
                      : t("diagnostics.checkIdle"),
            value: t("diagnostics.channelsDetail", {
                calls: numberOr(m?.callsEvolution),
                errors: numberOr(m?.errorsEvolution),
            }),
            detail: t("operation.metricEvolutionCalls"),
        },
    ];

    return (
        <main className="poph-dg">
            <header className="poph-dg-head">
                <div className="poph-dg-head__texts">
                    <p className="poph-dg-head__eyebrow">
                        {orgName === ""
                            ? t("diagnostics.pageTitle")
                            : t("diagnostics.eyebrow", { org: orgName })}
                    </p>
                    <h1 className="poph-dg-head__title">{t("diagnostics.pageTitle")}</h1>
                    <p className="poph-dg-head__description">
                        {t("diagnostics.description")}
                    </p>
                </div>
                <div className="poph-dg-head__actions">
                    <span className="poph-dg-head__updated" role="status" aria-live="polite">
                        {health.loading || metrics.loading || plugins.loading
                            ? t("operation.refreshing")
                            : updatedAt === null
                              ? ""
                              : t("operation.updatedAt", { time: formatTime(updatedAt) })}
                    </span>
                    <SofaButton
                        variant="subtle"
                        size="sm"
                        icon={<IconRefresh size={14} aria-hidden="true" />}
                        loading={health.loading || metrics.loading || plugins.loading}
                        onClick={() => void refresh()}
                    >
                        {t("operation.refresh")}
                    </SofaButton>
                    <SofaButton
                        variant="secondary"
                        size="sm"
                        icon={<IconCopy size={14} aria-hidden="true" />}
                        onClick={copyDiagnosis}
                    >
                        {t("diagnostics.copyDiagnosis")}
                    </SofaButton>
                </div>
            </header>

            {notice !== null && (
                <SofaBanner
                    tone="success"
                    className="poph-dg-notice"
                    title={notice}
                    dismissLabel={t("diagnostics.dismiss")}
                    onDismiss={() => setNotice(null)}
                />
            )}

            {firstLoad ? (
                <div className="poph-dg-loading" aria-busy="true" aria-label={t("diagnostics.loading")}>
                    <SofaSkeleton height={90} radius="14px" />
                    <SofaSkeleton lines={5} />
                </div>
            ) : everythingFailed ? (
                <SofaCard className="poph-dg-state">
                    <SofaErrorState
                        title={t("diagnostics.loadErrorTitle")}
                        description={t("diagnostics.loadErrorBody")}
                        retry={{ label: t("operation.retry"), onClick: () => void refresh() }}
                    />
                </SofaCard>
            ) : (
                <div className="poph-dg-stack">
                    <section className="poph-dg-summary" aria-labelledby="poph-dg-resumo">
                        <div className="poph-dg-panel__head">
                            <h2 id="poph-dg-resumo" className="poph-dg-panel__title">
                                {t("diagnostics.sectionSummary")}
                            </h2>
                        </div>
                        <div className="poph-dg-checks">
                            {summaryCards.map((card) => (
                                <SofaCard key={card.id} className="poph-dg-check">
                                    <div className="poph-dg-check__top">
                                        <span className="poph-dg-check__label">{card.label}</span>
                                        <SofaStatusIndicator tone={card.tone as "success" | "attention" | "danger" | "muted"}>
                                            {card.status}
                                        </SofaStatusIndicator>
                                    </div>
                                    <span className="poph-dg-check__value">{card.value}</span>
                                    {card.detail !== "" && (
                                        <span className="poph-dg-check__detail">{card.detail}</span>
                                    )}
                                </SofaCard>
                            ))}
                        </div>
                    </section>

                    <section className="poph-dg-panel" aria-labelledby="poph-dg-servidor">
                        <div className="poph-dg-panel__head">
                            <h2 id="poph-dg-servidor" className="poph-dg-panel__title">
                                {t("operation.sectionServer")}
                            </h2>
                        </div>
                        {health.error !== null && health.data !== null && (
                            <SofaBanner tone="warn" className="poph-dg-inline">
                                {t("operation.lastUpdateFailed", {
                                    message: messageFailure(health.error, t("operation.whatServerState")),
                                })}
                            </SofaBanner>
                        )}
                        {healthData === null ? (
                            <SofaErrorState
                                title={t("operation.serverLoadFailed")}
                                description={messageFailure(health.error, t("operation.whatServerState"))}
                                retry={{ label: t("operation.retry"), onClick: () => void refresh() }}
                            />
                        ) : (
                            <dl className="poph-dg-details">
                                <div>
                                    <dt>{t("operation.propertyStatus")}</dt>
                                    <dd>
                                        {healthOk
                                            ? t("operation.statusOnline")
                                            : t("operation.statusDegraded")}
                                    </dd>
                                </div>
                                <div>
                                    <dt>{t("operation.propertyServerVersion")}</dt>
                                    <dd>{healthData.version}</dd>
                                </div>
                                <div>
                                    <dt>{t("operation.propertyUptime")}</dt>
                                    <dd>{formatUptime(healthData.uptime_seconds)}</dd>
                                </div>
                                <div>
                                    <dt>{t("operation.propertyChatDatabase")}</dt>
                                    <dd>{formatDatabaseVersion(healthData.databases.harness)}</dd>
                                </div>
                                <div>
                                    <dt>{t("operation.propertySearchDatabase")}</dt>
                                    <dd>{formatDatabaseVersion(healthData.databases.rag)}</dd>
                                </div>
                            </dl>
                        )}
                    </section>

                    <section className="poph-dg-panel" aria-labelledby="poph-dg-metricas">
                        <div className="poph-dg-panel__head">
                            <div>
                                <h2 id="poph-dg-metricas" className="poph-dg-panel__title">
                                    {t("operation.sectionMetrics")}
                                </h2>
                                <p className="poph-dg-muted">{t("diagnostics.sectionMetricsHint")}</p>
                            </div>
                        </div>
                        {metrics.error !== null && metrics.data !== null && (
                            <SofaBanner tone="warn" className="poph-dg-inline">
                                {t("operation.lastUpdateFailed", {
                                    message: messageFailure(metrics.error, t("operation.whatMetrics")),
                                })}
                            </SofaBanner>
                        )}
                        {m === null ? (
                            <SofaErrorState
                                title={t("operation.metricsLoadFailed")}
                                description={messageFailure(metrics.error, t("operation.whatMetrics"))}
                                retry={{ label: t("operation.retry"), onClick: () => void refresh() }}
                            />
                        ) : (
                            <>
                                <div className="poph-dg-metrics">
                                    {metricCards.map((card) => (
                                        <SofaMetricCard
                                            key={card.label}
                                            label={card.label}
                                            value={card.value}
                                            hint={card.hint}
                                        />
                                    ))}
                                </div>
                                <div className="poph-dg-boot">
                                    <h3 className="poph-dg-subtitle">
                                        {t("operation.subtitleSinceBoot")}
                                    </h3>
                                    <div className="poph-dg-metrics poph-dg-metrics--boot">
                                        <SofaMetricCard
                                            label={t("operation.metricLlmCalls")}
                                            value={numberOr(m.callsLlm)}
                                            hint={t("operation.valueWithErrors", {
                                                value: numberOr(m.callsLlm),
                                                errors: numberOr(m.errorsLlm),
                                            })}
                                        />
                                        <SofaMetricCard
                                            label={t("operation.metricJevCalls")}
                                            value={numberOr(m.callsJev)}
                                            hint={t("operation.valueWithErrors", {
                                                value: numberOr(m.callsJev),
                                                errors: numberOr(m.errorsJev),
                                            })}
                                        />
                                        <SofaMetricCard
                                            label={t("operation.metricEvolutionCalls")}
                                            value={numberOr(m.callsEvolution)}
                                            hint={t("operation.valueWithErrors", {
                                                value: numberOr(m.callsEvolution),
                                                errors: numberOr(m.errorsEvolution),
                                            })}
                                        />
                                        <SofaMetricCard
                                            label={t("operation.metricTokens")}
                                            value={numberOr(m.tokens)}
                                            hint={t("operation.subtitleSinceBoot")}
                                        />
                                    </div>
                                </div>
                            </>
                        )}
                    </section>

                    <section className="poph-dg-panel" aria-labelledby="poph-dg-plugins">
                        <div className="poph-dg-panel__head">
                            <div>
                                <h2 id="poph-dg-plugins" className="poph-dg-panel__title">
                                    {t("operation.sectionPlugins")}
                                </h2>
                                <p className="poph-dg-muted">{t("diagnostics.sectionPluginsHint")}</p>
                            </div>
                        </div>
                        {plugins.error !== null && plugins.data !== null && (
                            <SofaBanner tone="warn" className="poph-dg-inline">
                                {t("operation.lastUpdateFailed", {
                                    message: messageFailure(plugins.error, t("operation.whatPluginList")),
                                })}
                            </SofaBanner>
                        )}
                        {plugins.data === null ? (
                            <SofaErrorState
                                title={t("operation.pluginsLoadFailed")}
                                description={messageFailure(plugins.error, t("operation.whatPluginList"))}
                                retry={{ label: t("operation.retry"), onClick: () => void refresh() }}
                            />
                        ) : plugins.data.length === 0 ? (
                            <p className="poph-dg-muted">{t("diagnostics.pluginsEmpty")}</p>
                        ) : (
                            <ul className="poph-dg-plugins">
                                {plugins.data.map((item) => (
                                    <PluginRow
                                        key={item.kind}
                                        item={item}
                                        onOpen={() => void openPlugin(item.kind)}
                                    />
                                ))}
                            </ul>
                        )}
                    </section>

                    <section className="poph-dg-panel" aria-labelledby="poph-dg-cluster">
                        <div className="poph-dg-panel__head">
                            <div>
                                <h2 id="poph-dg-cluster" className="poph-dg-panel__title">
                                    {t("operation.sectionCluster")}
                                </h2>
                                <p className="poph-dg-muted">{t("diagnostics.sectionClusterHint")}</p>
                            </div>
                            <SofaButton
                                variant="secondary"
                                size="sm"
                                loading={clusterBusy}
                                disabled={clusterBusy}
                                onClick={() => setClusterConfirm(true)}
                            >
                                {t("operation.clusterReload")}
                            </SofaButton>
                        </div>
                        {clusterFailure !== null && (
                            <ClusterFailure
                                failure={clusterFailure}
                                onRetry={() => setClusterConfirm(true)}
                            />
                        )}
                        {clusterReport !== null && (
                            <ClusterReport report={clusterReport} />
                        )}
                        {clusterReport === null && clusterFailure === null && !clusterBusy && (
                            <p className="poph-dg-muted">{t("operation.clusterEmpty")}</p>
                        )}
                        {clusterBusy && (
                            <div className="poph-dg-cluster__busy">
                                <SofaSpinner size={16} label={t("operation.clusterReloading")} />
                                <span>{t("operation.clusterReloading")}</span>
                            </div>
                        )}
                    </section>

                    <section className="poph-dg-panel" aria-labelledby="poph-dg-comandos">
                        <div className="poph-dg-panel__head">
                            <div>
                                <h2 id="poph-dg-comandos" className="poph-dg-panel__title">
                                    {t("diagnostics.sectionCommands")}
                                </h2>
                                <p className="poph-dg-muted">{t("diagnostics.commandsHelp")}</p>
                            </div>
                        </div>
                        <div className="poph-dg-commands">
                            {[
                                t("diagnostics.commandDoctor"),
                                t("diagnostics.commandReload"),
                            ].map((command) => (
                                <div className="poph-dg-command" key={command}>
                                    <code>{command}</code>
                                    <SofaButton
                                        variant="subtle"
                                        size="sm"
                                        icon={<IconCopy size={13} aria-hidden="true" />}
                                        onClick={() => void copyText(command, t("diagnostics.copiedCommand"))}
                                    >
                                        {t("diagnostics.copyCommand")}
                                    </SofaButton>
                                </div>
                            ))}
                        </div>
                    </section>
                </div>
            )}

            <SofaConfirmDialog
                open={clusterConfirm}
                onOpenChange={(open) => {
                    if (!open && !clusterBusy) setClusterConfirm(false);
                }}
                title={t("operation.clusterConfirmTitle")}
                description={t("operation.clusterConfirmDescription")}
                confirmLabel={t("operation.clusterConfirmAction")}
                cancelLabel={t("common.cancel")}
                closeLabel={t("operation.clusterConfirmClose")}
                onConfirm={() => void reloadMap()}
                loading={clusterBusy}
            />

            <SofaDrawer
                open={pluginOpen}
                onOpenChange={(open) => {
                    if (!open) {
                        setPluginOpen(false);
                        setPluginManifest(null);
                        setPluginError(null);
                    }
                }}
                title={t("diagnostics.pluginDrawerTitle", { kind: pluginKind })}
                description={t("diagnostics.pluginDrawerHint")}
                closeLabel={t("common.cancel")}
                size="md"
            >
                {pluginLoading ? (
                    <SofaSkeleton lines={5} />
                ) : pluginError !== null ? (
                    <SofaErrorState
                        title={t("operation.pluginConsultFailed", { kind: pluginKind })}
                        description={pluginFailure(pluginError)}
                        retry={{
                            label: t("operation.retry"),
                            onClick: () => void openPlugin(pluginKind),
                        }}
                    />
                ) : pluginManifest !== null ? (
                    <dl className="poph-dg-details poph-dg-details--single">
                        <div>
                            <dt>{t("operation.propertyName")}</dt>
                            <dd>{pluginManifest.name}</dd>
                        </div>
                        <div>
                            <dt>{t("operation.propertyKind")}</dt>
                            <dd>{pluginManifest.kind}</dd>
                        </div>
                        <div>
                            <dt>{t("operation.propertyVersion")}</dt>
                            <dd>{pluginManifest.version}</dd>
                        </div>
                        <div>
                            <dt>{t("operation.propertyConfigFields")}</dt>
                            <dd>{formatNumber(manifestSummary(pluginManifest).configuration)}</dd>
                        </div>
                        <div>
                            <dt>{t("operation.propertySecretFields")}</dt>
                            <dd>{formatNumber(manifestSummary(pluginManifest).secrets)}</dd>
                        </div>
                    </dl>
                ) : null}
            </SofaDrawer>
        </main>
    );
}
