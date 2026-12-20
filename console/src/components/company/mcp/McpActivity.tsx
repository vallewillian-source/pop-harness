import { useCallback, useEffect, useState } from "react";
import {
    IconClock,
    IconRefresh,
    SofaButton,
    SofaEmptyState,
    SofaErrorState,
    SofaSkeleton,
    SofaStatusIndicator,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../../api/client";
import { listMcpActivity, type McpActivity as McpActivityRow } from "../../../api/mcp";
import { useI18n } from "../../../i18n";
import type { TranslationKey } from "../../../i18n/catalog";

export type McpActivityProps = {
    orgId: string;
    narrow: boolean;
};

const OUTCOME_LABEL: Record<string, TranslationKey> = {
    success: "company.mcpActivityOutcomeSuccess",
    error: "company.mcpActivityOutcomeFailure",
    org_disabled: "company.mcpActivityOutcomeOrgDisabled",
    toolset_disabled: "company.mcpActivityOutcomeToolsetDisabled",
    insufficient_scope: "company.mcpActivityOutcomeInsufficientScope",
    rate_limited: "company.mcpActivityOutcomeRateLimited",
    transport_error: "company.mcpActivityOutcomeTransportError",
    invalid_params: "company.mcpActivityOutcomeInvalidParams",
};

function outcomeKey(outcome: string | null | undefined): TranslationKey {
    if (outcome === null || outcome === undefined || outcome === "") {
        return "company.mcpActivityOutcomeFailure";
    }
    return OUTCOME_LABEL[outcome] ?? "company.mcpActivityOutcomeFailure";
}

function actorLabel(row: McpActivityRow): string {
    if (row.key_label !== null && row.key_label !== undefined && row.key_label !== "") {
        return row.key_label;
    }
    if (row.actor_id !== null && row.actor_id !== undefined && row.actor_id !== "") {
        return row.actor_id;
    }
    return row.actor_kind;
}

function toolLabel(row: McpActivityRow): string {
    if (row.tool !== null && row.tool !== undefined && row.tool !== "") return row.tool;
    return row.action;
}

function statusLabel(row: McpActivityRow): string {
    return row.http_status === null || row.http_status === undefined
        ? "—"
        : String(row.http_status);
}

export function McpActivity({ orgId, narrow }: McpActivityProps) {
    const { translate: t, formatDateTime } = useI18n();
    const [rows, setRows] = useState<McpActivityRow[] | null>(null);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<string | null>(null);

    const load = useCallback(async () => {
        setLoading(true);
        setError(null);
        try {
            setRows(await listMcpActivity(orgId));
        } catch (failure) {
            setRows(null);
            setError(
                failure instanceof ApiError
                    ? failure.message
                    : t("company.mcpActivityErrorBody"),
            );
        } finally {
            setLoading(false);
        }
    }, [orgId, t]);

    useEffect(() => {
        setRows(null);
        void load();
    }, [load]);

    return (
        <section
            className="poph-co-panel poph-mcp-panel"
            aria-labelledby="poph-mcp-activity"
        >
            <div className="poph-co-panel__head">
                <div>
                    <h2 id="poph-mcp-activity" className="poph-co-panel__title">
                        {t("company.mcpActivityTitle")}
                    </h2>
                    <p className="poph-co-muted poph-co-panel__subtitle">
                        {t("company.mcpActivityBody")}
                    </p>
                </div>
                <div className="poph-co-panel__actions">
                    <SofaButton
                        variant="subtle"
                        size="sm"
                        icon={<IconRefresh size={14} aria-hidden="true" />}
                        loading={loading}
                        onClick={() => void load()}
                    >
                        {t("company.mcpActivityRefresh")}
                    </SofaButton>
                </div>
            </div>

            {loading && rows === null ? (
                <div
                    className="poph-co-access__skeleton"
                    aria-busy="true"
                    aria-label={t("company.mcpActivityLoading")}
                >
                    <SofaSkeleton lines={4} />
                </div>
            ) : error !== null && rows === null ? (
                <SofaErrorState
                    title={t("company.mcpActivityErrorTitle")}
                    description={error}
                    retry={{ label: t("company.retry"), onClick: () => void load() }}
                />
            ) : rows !== null && rows.length === 0 ? (
                <SofaEmptyState
                    icon={<IconClock size={22} aria-hidden="true" />}
                    title={t("company.mcpActivityEmptyTitle")}
                    description={t("company.mcpActivityEmptyBody")}
                />
            ) : narrow ? (
                <div className="poph-co-access-cards">
                    {(rows ?? []).map((row) => {
                        const ok = row.outcome === "success";
                        return (
                            <article
                                key={row.id}
                                className="poph-co-access-card"
                                data-activity-id={row.id}
                            >
                                <div className="poph-co-access-card__top">
                                    <span className="poph-co-table__label">
                                        {toolLabel(row)}
                                    </span>
                                    <SofaStatusIndicator tone={ok ? "success" : "danger"}>
                                        {t(outcomeKey(row.outcome))}
                                    </SofaStatusIndicator>
                                </div>
                                <div className="poph-co-access-card__meta">
                                    <span className="poph-mcp-mono">
                                        {formatDateTime(row.created_at)}
                                    </span>
                                    <span>{actorLabel(row)}</span>
                                    <span className="poph-mcp-mono">{statusLabel(row)}</span>
                                </div>
                            </article>
                        );
                    })}
                </div>
            ) : (
                <div className="poph-co-table-wrap">
                    <table
                        className="poph-co-table"
                        aria-label={t("company.mcpActivityTitle")}
                    >
                        <thead>
                            <tr>
                                <th scope="col">{t("company.mcpActivityColumnTime")}</th>
                                <th scope="col">{t("company.mcpActivityColumnTool")}</th>
                                <th scope="col">{t("company.mcpActivityColumnActor")}</th>
                                <th scope="col">{t("company.mcpActivityColumnOutcome")}</th>
                                <th scope="col">{t("company.mcpActivityColumnStatus")}</th>
                            </tr>
                        </thead>
                        <tbody>
                            {(rows ?? []).map((row) => {
                                const ok = row.outcome === "success";
                                return (
                                    <tr key={row.id}>
                                        <td>
                                            <span className="poph-mcp-mono">
                                                {formatDateTime(row.created_at)}
                                            </span>
                                        </td>
                                        <td>
                                            <span className="poph-co-table__label">
                                                {toolLabel(row)}
                                            </span>
                                        </td>
                                        <td>{actorLabel(row)}</td>
                                        <td>
                                            <SofaStatusIndicator tone={ok ? "success" : "danger"}>
                                                {t(outcomeKey(row.outcome))}
                                            </SofaStatusIndicator>
                                        </td>
                                        <td>
                                            <span className="poph-mcp-mono">
                                                {statusLabel(row)}
                                            </span>
                                        </td>
                                    </tr>
                                );
                            })}
                        </tbody>
                    </table>
                </div>
            )}
        </section>
    );
}
