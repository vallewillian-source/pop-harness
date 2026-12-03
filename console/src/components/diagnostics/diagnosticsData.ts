import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError, type Health } from "../../api/client";
import {
    fetchHealth,
    fetchMetrics,
    listPlugins,
    type InstanceHealth,
    type Measurements,
    type PluginItem,
} from "../../api/operation";
import { translate } from "../../i18n";
import { formatNumber } from "../../i18n/format";

export const REFRESH_INTERVAL_MS = 15_000;

export type Loadable<T> = {
    data: T | null;
    loading: boolean;
    error: unknown | null;
};

export type DiagnosticsData = {
    health: Loadable<InstanceHealth>;
    metrics: Loadable<Measurements>;
    plugins: Loadable<PluginItem[]>;
    updatedAt: Date | null;
    refresh: () => Promise<void>;
};

export function formatUptime(seconds: number): string {
    const total = Math.max(0, Math.floor(seconds));
    const days = Math.floor(total / 86_400);
    const hours = Math.floor((total % 86_400) / 3_600);
    const minutes = Math.floor((total % 3_600) / 60);
    if (days > 0) {
        return translate(days === 1 ? "operation.uptimeDaysOne" : "operation.uptimeDaysMany", {
            days,
            hours,
        });
    }
    if (hours > 0) return translate("operation.uptimeHours", { hours, minutes });
    if (minutes > 0) return translate("operation.uptimeMinutes", { minutes });
    return translate("operation.uptimeLessThanMinute");
}

export function formatMemory(bytes: number): string {
    const kb = 1024;
    const mb = kb * 1024;
    const gb = mb * 1024;
    const value = (number: number, unit: string) =>
        `${formatNumber(number, { maximumFractionDigits: 1 })} ${unit}`;
    if (bytes >= gb) return value(bytes / gb, "GB");
    if (bytes >= mb) return value(bytes / mb, "MB");
    return value(bytes / kb, "KB");
}

export function formatDatabaseVersion(version: number): string {
    return version > 0
        ? translate("operation.schemaVersion", { version })
        : translate("operation.schemaVersionMissing");
}

export function numberOr(value: number | undefined): string {
    return value === undefined ? translate("operation.notInformed") : formatNumber(value);
}

export function memoryOr(value: number | undefined): string {
    return value === undefined ? translate("operation.notInformed") : formatMemory(value);
}

export function messageFailure(error: unknown, what: string): string {
    if (error instanceof ApiError) {
        if (error.noServer) return translate("operation.errorOffline");
        if (error.status === 401) return translate("operation.errorSession");
        if (error.status === 403) return translate("operation.errorForbidden");
        if (error.status === 404) return translate("operation.errorNotFound", { what });
        if (error.status >= 500) {
            return translate("operation.errorServer", { status: error.status });
        }
        return error.message;
    }
    return translate("operation.errorGeneric");
}

export type FailureReload =
    | { type: "invalid"; file: string | null; problems: string[] }
    | { type: "forbidden" }
    | { type: "offline" }
    | { type: "other"; error: unknown };

export function failureReload(error: unknown): FailureReload {
    if (error instanceof ApiError) {
        if (error.status === 400) {
            const raw: unknown = error.details;
            const details =
                raw !== null && typeof raw === "object" ? (raw as Record<string, unknown>) : {};
            const problems = Array.isArray(details["problemas"])
                ? details["problemas"].filter(
                      (item): item is string => typeof item === "string",
                  )
                : [];
            return {
                type: "invalid",
                file:
                    typeof details["arquivo"] === "string"
                        ? details["arquivo"]
                        : null,
                problems: problems.length > 0 ? problems : [error.message],
            };
        }
        if (error.status === 403) return { type: "forbidden" };
        if (error.noServer) return { type: "offline" };
    }
    return { type: "other", error };
}

export function pluginFailure(error: unknown): string {
    if (error instanceof ApiError && error.status === 404) {
        return translate("operation.pluginNotDeclared");
    }
    if (error instanceof ApiError && error.status === 503) {
        return translate("operation.pluginNotResponding");
    }
    return messageFailure(error, translate("operation.whatPlugin"));
}

function loadable<T>(): Loadable<T> {
    return { data: null, loading: true, error: null };
}

export function useDiagnosticsData(orgId: string): DiagnosticsData {
    const [health, setHealth] = useState<Loadable<InstanceHealth>>(loadable);
    const [metrics, setMetrics] = useState<Loadable<Measurements>>(loadable);
    const [plugins, setPlugins] = useState<Loadable<PluginItem[]>>(loadable);
    const [updatedAt, setUpdatedAt] = useState<Date | null>(null);
    const inProgress = useRef(false);
    const alive = useRef(true);

    useEffect(() => {
        alive.current = true;
        return () => {
            alive.current = false;
        };
    }, []);

    const refresh = useCallback(async () => {
        if (inProgress.current) return;
        inProgress.current = true;
        setHealth((current) => ({ ...current, loading: true }));
        setMetrics((current) => ({ ...current, loading: true }));
        setPlugins((current) => ({ ...current, loading: true }));

        const [healthResult, metricsResult, pluginsResult] = await Promise.allSettled([
            fetchHealth(),
            fetchMetrics(),
            listPlugins(orgId),
        ]);
        inProgress.current = false;
        if (!alive.current) return;

        if (healthResult.status === "fulfilled") {
            setHealth({ data: healthResult.value, loading: false, error: null });
        } else {
            setHealth((current) => ({
                data: current.data,
                loading: false,
                error: healthResult.reason,
            }));
        }
        if (metricsResult.status === "fulfilled") {
            setMetrics({ data: metricsResult.value, loading: false, error: null });
        } else {
            setMetrics((current) => ({
                data: current.data,
                loading: false,
                error: metricsResult.reason,
            }));
        }
        if (pluginsResult.status === "fulfilled") {
            setPlugins({ data: pluginsResult.value, loading: false, error: null });
        } else {
            setPlugins((current) => ({
                data: current.data,
                loading: false,
                error: pluginsResult.reason,
            }));
        }
        setUpdatedAt(new Date());
    }, [orgId]);

    useEffect(() => {
        void refresh();
        const timer = window.setInterval(() => {
            if (document.visibilityState === "visible") void refresh();
        }, REFRESH_INTERVAL_MS);
        return () => window.clearInterval(timer);
    }, [refresh]);

    return { health, metrics, plugins, updatedAt, refresh };
}

export function healthOf(health: Loadable<InstanceHealth>): Health | null {
    return health.data?.health ?? null;
}
