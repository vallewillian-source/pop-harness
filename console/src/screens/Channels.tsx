import { useNavigate, useParams } from "react-router-dom";
import {
    IconMessage,
    SofaButton,
    SofaCard,
    SofaCountChip,
    SofaEmptyState,
    SofaErrorState,
    SofaSkeleton,
    SofaStatusIndicator,
    type SofaStatusTone,
} from "@sofacoding/sofa-ui";
import { KIND_WHATSAPP } from "../api/integrations";
import { integrationPhone, useHomeData, type HomeData } from "../components/shell/homeData";
import { useI18n } from "../i18n";
import type { I18n } from "../i18n/types";
import "../styles/interim.css";

type Translator = I18n["translate"];

type ChannelRow = {
    key: string;
    agentId: string;
    agentName: string;
    kind: string;
    state: string;
    phone?: string;
};

const SITE_KINDS = new Set(["site", "website", "web", "chat"]);

function channelRows(data: HomeData | null): ChannelRow[] {
    if (data === null) return [];
    const rows: ChannelRow[] = [];
    for (const agent of data.agents) {
        for (const item of data.integrations[agent.id] ?? []) {
            rows.push({
                key: `${agent.id}-${item.id}`,
                agentId: agent.id,
                agentName: agent.name,
                kind: item.kind,
                state: item.connection_state,
                phone: integrationPhone(item),
            });
        }
    }
    return rows.sort((a, b) => a.agentName.localeCompare(b.agentName));
}

function kindLabel(kind: string, t: Translator): string {
    if (kind === KIND_WHATSAPP) return t("home.channelWhatsapp");
    if (SITE_KINDS.has(kind)) return t("home.channelSite");
    return kind;
}

function stateLabel(state: string, t: Translator): string {
    switch (state) {
        case "connected":
            return t("channels.statusConnected");
        case "disconnected":
            return t("channels.statusDisconnected");
        case "awaiting_scan":
            return t("channels.statusAwaitingScan");
        case "connecting":
            return t("channels.statusConnecting");
        default:
            return state;
    }
}

function stateTone(state: string): SofaStatusTone {
    switch (state) {
        case "connected":
            return "success";
        case "connecting":
        case "awaiting_scan":
            return "attention";
        case "disconnected":
            return "danger";
        default:
            return "muted";
    }
}

function errorText(error: unknown): string | undefined {
    return error instanceof Error && error.message ? error.message : undefined;
}

export function Channels() {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { translate: t } = useI18n();
    const { data, loading, error, reload } = useHomeData(orgId);
    const base = `/orgs/${encodeURIComponent(orgId)}`;
    const rows = channelRows(data);
    const firstAgent = data?.agents[0]?.id;
    const connectRoute =
        firstAgent === undefined
            ? `${base}/agents`
            : `${base}/agents/${encodeURIComponent(firstAgent)}/integrations`;

    const body = (() => {
        if (loading && data === null) {
            return (
                <div className="poph-interim__list" role="status" aria-busy="true">
                    <span className="sofa-visually-hidden">{t("common.loading")}</span>
                    <SofaSkeleton height={84} radius="14px" />
                    <SofaSkeleton height={84} radius="14px" />
                </div>
            );
        }
        if (error !== null && data === null) {
            return (
                <SofaErrorState
                    title={t("channels.loadError")}
                    details={errorText(error)}
                    retry={{ label: t("channels.retry"), onClick: reload }}
                />
            );
        }
        if (rows.length === 0) {
            return (
                <SofaCard padding="md">
                    <SofaEmptyState
                        icon={<IconMessage size={18} />}
                        title={t("channels.emptyTitle")}
                        description={t("channels.emptyBody")}
                        action={
                            <SofaButton variant="primary" onClick={() => navigate(connectRoute)}>
                                {t("channels.emptyAction")}
                            </SofaButton>
                        }
                    />
                </SofaCard>
            );
        }
        return (
            <div className="poph-interim__list">
                {rows.map((row) => (
                    <SofaCard key={row.key} padding="md">
                        <div className="poph-interim__channel">
                            <div className="poph-interim__channel-main">
                                <h3 className="poph-interim__card-title">{row.agentName}</h3>
                                <p className="poph-interim__channel-meta">
                                    <span className="poph-interim__chip">
                                        {kindLabel(row.kind, t)}
                                    </span>
                                    {row.phone !== undefined && (
                                        <span className="poph-interim__channel-phone">
                                            {row.phone}
                                        </span>
                                    )}
                                </p>
                            </div>
                            <div className="poph-interim__channel-side">
                                <SofaStatusIndicator tone={stateTone(row.state)}>
                                    {stateLabel(row.state, t)}
                                </SofaStatusIndicator>
                                <SofaButton
                                    variant="secondary"
                                    className="poph-interim__button"
                                    onClick={() =>
                                        navigate(
                                            `${base}/agents/${encodeURIComponent(row.agentId)}/integrations`,
                                        )
                                    }
                                >
                                    {t("channels.manage")}
                                </SofaButton>
                            </div>
                        </div>
                    </SofaCard>
                ))}
            </div>
        );
    })();

    return (
        <div className="poph-interim">
            <header className="poph-interim__header">
                <div className="poph-interim__heading">
                    <h1 className="poph-interim__title">{t("channels.pageTitle")}</h1>
                    <p className="poph-interim__description">{t("channels.pageDescription")}</p>
                </div>
                {rows.length > 0 && (
                    <SofaCountChip className="poph-interim__count">
                        {rows.length === 1
                            ? t("channels.countOne")
                            : t("channels.countMany", { count: rows.length })}
                    </SofaCountChip>
                )}
            </header>
            {body}
        </div>
    );
}
