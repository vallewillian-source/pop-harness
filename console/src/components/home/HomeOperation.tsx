import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import {
    IconArrowRight,
    SofaCard,
    SofaCountChip,
    SofaSkeleton,
    SofaStatusDot,
} from "@sofacoding/sofa-ui";
import {
    loadHomeOperation,
    type HomeOperation as HomeOperationData,
} from "../../api/homeOperation";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";
import type { TranslationParams } from "../../i18n/types";

type Translate = (key: TranslationKey, params?: TranslationParams) => string;

const NEUTRAL: HomeOperationData = {
    queue: {
        count: 0,
        oldest_waiting_at: null,
        department_id: null,
        department_name: null,
    },
    ai: { count: 0, by_agent: [] },
    team: { count: 0, mine: 0 },
    channels: { connected: 0, total: 0, online: false, items: [] },
    generated_at: 0,
};

function queueMinutes(data: HomeOperationData): number | null {
    const oldest = data.queue.oldest_waiting_at;
    if (oldest === null || oldest === undefined) return null;
    if (!Number.isFinite(oldest) || !Number.isFinite(data.generated_at)) return null;
    return Math.max(0, Math.floor((data.generated_at - oldest) / 60_000));
}

// Mirrors SITE_KINDS from console/src/components/channels/channelData.ts; keep the list in sync.
const SITE_KINDS: readonly string[] = [
    "webchat",
    "web-chat",
    "site",
    "site-chat",
    "website",
    "chat",
];

function channelLabel(channel: string, translate: Translate): string {
    const kind = channel.trim().toLowerCase();
    if (kind === "whatsapp") return translate("home.channelWhatsapp");
    if (SITE_KINDS.includes(kind)) return translate("home.channelSite");
    if (kind === "element") return translate("home.channelElement");
    return translate("home.channelUnknown");
}

export type UseHomeOperation = {
    data: HomeOperationData | null;
    loading: boolean;
};

export function useHomeOperation(orgId: string): UseHomeOperation {
    const [data, setData] = useState<HomeOperationData | null>(null);
    const [loading, setLoading] = useState(true);
    const [loadedOrg, setLoadedOrg] = useState(orgId);

    useEffect(() => {
        let alive = true;
        setLoadedOrg(orgId);
        setData(null);
        setLoading(true);
        loadHomeOperation(orgId)
            .then((result) => {
                if (!alive) return;
                setData(result);
                setLoading(false);
            })
            .catch((error: unknown) => {
                if (!alive) return;
                console.error("Failed to load the home operation snapshot", error);
                setData(null);
                setLoading(false);
            });
        return () => {
            alive = false;
        };
    }, [orgId]);

    return { data, loading: loading || loadedOrg !== orgId };
}

function MetricSkeleton() {
    return (
        <div className="poph-hm-metric">
            <div className="poph-hm-metric__top">
                <SofaSkeleton width={96} height={14} />
            </div>
            <div className="poph-hm-metric__value">
                <SofaSkeleton width={24} height={22} />
            </div>
            <div className="poph-hm-metric__footer">
                <SofaSkeleton width={72} height={12} />
            </div>
        </div>
    );
}

function HomeOperationSkeleton() {
    const { translate } = useI18n();
    return (
        <SofaCard padding="none" className="poph-hm-operation poph-hm-operation--loading">
            <div className="poph-hm-operation__loading" role="status" aria-busy="true">
                <span className="sofa-visually-hidden">{translate("common.loading")}</span>
                <div className="poph-hm-operation__head">
                    <div className="poph-hm-operation__title">
                        <SofaSkeleton width={110} height={20} />
                        <SofaSkeleton width={27} height={18} radius="4px" />
                    </div>
                    <div className="poph-hm-operation__meta">
                        <SofaSkeleton width={106} height={14} />
                        <SofaSkeleton width={105} height={18} />
                    </div>
                </div>
                <div className="poph-hm-operation__slots">
                    {[0, 1, 2, 3].map((index) => (
                        <MetricSkeleton key={index} />
                    ))}
                </div>
            </div>
        </SofaCard>
    );
}

export type HomeOperationProps = {
    orgId: string;
    operation?: UseHomeOperation;
};

type HomeOperationViewProps = {
    orgId: string;
    data: HomeOperationData | null;
    loading: boolean;
};

function HomeOperationView({ orgId, data, loading }: HomeOperationViewProps) {
    const { translate } = useI18n();

    if (loading) return <HomeOperationSkeleton />;

    const operation = data ?? NEUTRAL;
    const base = `/orgs/${encodeURIComponent(orgId)}`;
    const total = operation.queue.count + operation.ai.count + operation.team.count;
    const minutes = queueMinutes(operation);
    const department = operation.queue.department_name;
    const aiFooter = operation.ai.by_agent
        .slice(0, 3)
        .map((agent) => `${agent.name} (${agent.count})`)
        .join(" · ");
    const teamMine =
        operation.team.mine === 1
            ? translate("home.operationTeamMineOne")
            : operation.team.mine > 1
              ? translate("home.operationTeamMineMany", { count: operation.team.mine })
              : "";
    const channelNames = operation.channels.items
        .filter((item) => item.connected)
        .map((item) => channelLabel(item.channel, translate))
        .join(" · ");
    const online = operation.channels.online;

    return (
        <SofaCard padding="none" className="poph-hm-operation">
            <div className="poph-hm-operation__head">
                <div className="poph-hm-operation__title">
                    <h2 className="poph-hm-operation__heading">
                        {translate("home.operationTitle")}
                    </h2>
                    <SofaCountChip className="poph-hm-operation__chip">{total}</SofaCountChip>
                </div>
                <div className="poph-hm-operation__meta">
                    {data !== null && (
                        <span className="poph-hm-operation__updated">
                            {translate("home.operationUpdatedNow")}
                        </span>
                    )}
                    <Link className="poph-hm-operation__open" to={`${base}/inbox`}>
                        {translate("home.operationOpenInbox")}
                        <IconArrowRight size={12} />
                    </Link>
                </div>
            </div>
            <div className="poph-hm-operation__slots">
                <Link
                    className={`poph-hm-metric${
                        operation.queue.count > 0 ? " poph-hm-metric--attention" : ""
                    }`}
                    to={`${base}/inbox?scope=queue`}
                >
                    <span className="poph-hm-metric__top">
                        <span className="poph-hm-metric__title">
                            {translate("home.operationQueueTitle")}
                        </span>
                        {operation.queue.count > 0 && minutes !== null && (
                            <span className="poph-hm-metric__chip">
                                {translate("home.operationQueueAge", { minutes })}
                            </span>
                        )}
                    </span>
                    <span className="poph-hm-metric__value">
                        <span className="poph-hm-metric__number">
                            {operation.queue.count}
                        </span>
                        {department !== null && department !== undefined && department !== "" && (
                            <span className="poph-hm-metric__suffix">
                                {translate("home.operationQueueIn", { department })}
                            </span>
                        )}
                    </span>
                    <span className="poph-hm-metric__footer poph-hm-metric__link">
                        {translate("home.operationViewQueue")}
                        <IconArrowRight size={12} />
                    </span>
                </Link>
                <Link className="poph-hm-metric" to={`${base}/inbox?scope=ai`}>
                    <span className="poph-hm-metric__top">
                        <span className="poph-hm-metric__title">
                            {translate("home.operationAiTitle")}
                        </span>
                    </span>
                    <span className="poph-hm-metric__value">
                        <span className="poph-hm-metric__number">{operation.ai.count}</span>
                        <span className="poph-hm-metric__suffix">
                            {translate("home.operationAiInProgress")}
                        </span>
                    </span>
                    <span className="poph-hm-metric__footer">{aiFooter}</span>
                </Link>
                <Link className="poph-hm-metric" to={`${base}/inbox?scope=mine`}>
                    <span className="poph-hm-metric__top">
                        <span className="poph-hm-metric__title">
                            {translate("home.operationTeamTitle")}
                        </span>
                    </span>
                    <span className="poph-hm-metric__value">
                        <span className="poph-hm-metric__number">{operation.team.count}</span>
                        <span className="poph-hm-metric__suffix">
                            {translate("home.operationTeamInProgress")}
                        </span>
                    </span>
                    <span className="poph-hm-metric__footer">{teamMine}</span>
                </Link>
                <Link className="poph-hm-metric" to={`${base}/channels`}>
                    <span className="poph-hm-metric__top">
                        <span className="poph-hm-metric__title">
                            {translate("home.operationChannelsTitle")}
                        </span>
                        <span
                            className={`poph-hm-metric__status${
                                online ? " poph-hm-metric__status--online" : ""
                            }`}
                        >
                            <SofaStatusDot tone={online ? "success" : "muted"} />
                            {online
                                ? translate("home.operationOnline")
                                : translate("home.operationOffline")}
                        </span>
                    </span>
                    <span className="poph-hm-metric__value">
                        <span className="poph-hm-metric__number">
                            {operation.channels.connected}
                        </span>
                        <span className="poph-hm-metric__suffix">
                            {translate("home.operationChannelsConnected", {
                                connected: operation.channels.connected,
                                total: operation.channels.total,
                            })}
                        </span>
                    </span>
                    <span className="poph-hm-metric__footer">{channelNames}</span>
                </Link>
            </div>
        </SofaCard>
    );
}

function HomeOperationFetched({ orgId }: { orgId: string }) {
    const operation = useHomeOperation(orgId);
    return <HomeOperationView orgId={orgId} data={operation.data} loading={operation.loading} />;
}

export function HomeOperation({ orgId, operation }: HomeOperationProps) {
    if (operation !== undefined) {
        return <HomeOperationView orgId={orgId} data={operation.data} loading={operation.loading} />;
    }
    return <HomeOperationFetched orgId={orgId} />;
}
