import { useId } from "react";
import { Link } from "react-router-dom";
import {
    IconAlertTriangle,
    IconArrowRight,
    IconChevronRight,
    IconMessage,
    IconPhone,
    IconPlay,
    SofaCard,
    SofaSkeleton,
} from "@sofacoding/sofa-ui";
import type { Agent } from "../../api/agents";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";
import { AgentAvatar } from "../agents/AgentAvatar";
import { IconGlobe } from "../shell/icons";
import { shortAgo } from "./homeTime";
import type {
    AssistantChannelKind,
    AssistantHealth,
    AssistantHealthKind,
} from "./assistantHealth";

export type AssistantCardProps = {
    orgId: string;
    agent: Agent;
    health: AssistantHealth;
    liveCount: number | null;
    liveLoading: boolean;
};

const STATE_KEY: Record<AssistantHealthKind, TranslationKey> = {
    live: "home.assistantStateLive",
    disconnected: "home.assistantStateDisconnected",
    "no-channel": "home.assistantStateNoChannel",
    paused: "home.assistantStatePaused",
    archived: "home.assistantStateArchived",
};

const DETAIL_KEY: Record<Exclude<AssistantHealthKind, "live">, TranslationKey> = {
    disconnected: "home.assistantDetailDisconnected",
    "no-channel": "home.assistantDetailNoChannel",
    paused: "home.assistantDetailPaused",
    archived: "home.assistantDetailArchived",
};

const CHANNEL_KEY: Record<AssistantChannelKind, TranslationKey> = {
    whatsapp: "home.channelWhatsapp",
    site: "home.channelSite",
    element: "home.channelElement",
};

function ChannelIcon({ kind, size }: { kind: AssistantChannelKind; size: number }) {
    if (kind === "whatsapp") return <IconPhone size={size} aria-hidden="true" />;
    if (kind === "site") return <IconGlobe size={size} aria-hidden="true" />;
    return <IconMessage size={size} aria-hidden="true" />;
}

function LiveDetail({ count }: { count: number }) {
    const { translate } = useI18n();
    if (count === 0) return <>{translate("home.assistantLiveNone")}</>;
    if (count === 1) {
        const text = translate("home.assistantLiveOne");
        const match = /^1(.*)$/.exec(text);
        return (
            <>
                <span className="poph-hm-agent__count">1</span>
                {match === null ? text : match[1]}
            </>
        );
    }
    const marker = "\u0000";
    const [before = "", after = ""] = translate("home.assistantLiveMany", {
        count: marker,
    }).split(marker);
    return (
        <>
            {before}
            <span className="poph-hm-agent__count">{count}</span>
            {after}
        </>
    );
}

export function AssistantCard({
    orgId,
    agent,
    health,
    liveCount,
    liveLoading,
}: AssistantCardProps) {
    const { translate } = useI18n();
    const stateId = useId();
    const detailId = useId();
    const base = `/orgs/${encodeURIComponent(orgId)}/agents/${encodeURIComponent(agent.id)}`;
    const hasChannels = health.channels.length > 0;
    const flagDisconnected = health.kind === "live" || health.kind === "disconnected";
    const fixTone = health.fix?.kind === "connect" ? "warning" : "danger";

    return (
        <SofaCard
            padding="none"
            className={`poph-hm-agent poph-hm-agent--${health.kind}`}
        >
            <div className="poph-hm-agent__head">
                <AgentAvatar
                    className="poph-hm-agent__avatar"
                    name={agent.name.split(" ")[0] ?? agent.name}
                    size={36}
                    orgId={orgId}
                    agentId={agent.id}
                    avatarVersion={agent.avatar_version}
                    borderColor={agent.avatar_border_color}
                />
                <div className="poph-hm-agent__identity">
                    <h3 className="poph-hm-agent__name">
                        <Link
                            className="poph-hm-agent__link"
                            to={`${base}/instructions`}
                            aria-describedby={`${stateId} ${detailId}`}
                        >
                            {agent.name}
                        </Link>
                    </h3>
                    <p className="poph-hm-agent__role">
                        {agent.description.trim() === ""
                            ? translate("home.assistantRoleFallback")
                            : agent.description}
                    </p>
                </div>
                <IconChevronRight
                    size={14}
                    aria-hidden="true"
                    className="poph-hm-agent__chevron"
                />
            </div>

            <div className="poph-hm-agent__state" id={stateId}>
                <span
                    className={`poph-hm-agent__dot poph-hm-agent__dot--${health.tone}`}
                    aria-hidden="true"
                />
                <span className="poph-hm-agent__state-label">
                    {translate(STATE_KEY[health.kind])}
                </span>
                {hasChannels && (
                    <>
                        <span className="poph-hm-agent__sep" aria-hidden="true">
                            ·
                        </span>
                        <span className="poph-hm-agent__channels">
                            {health.channels.map((channel) => {
                                const label = translate(CHANNEL_KEY[channel.kind]);
                                const flagged = flagDisconnected && !channel.connected;
                                return (
                                    <span
                                        className={
                                            flagged
                                                ? "poph-hm-agent__chip poph-hm-agent__chip--alert"
                                                : "poph-hm-agent__chip"
                                        }
                                        key={channel.kind}
                                        title={
                                            flagged
                                                ? translate("home.assistantChannelDisconnected", {
                                                      channel: label,
                                                  })
                                                : undefined
                                        }
                                    >
                                        {flagged ? (
                                            <IconAlertTriangle size={11} aria-hidden="true" />
                                        ) : (
                                            <ChannelIcon kind={channel.kind} size={12} />
                                        )}
                                        <span>{label}</span>
                                    </span>
                                );
                            })}
                        </span>
                    </>
                )}
            </div>

            <div className="poph-hm-agent__meta" id={detailId}>
                {health.kind === "live" ? (
                    liveLoading ? (
                        <SofaSkeleton width={155} height={15} />
                    ) : liveCount === null ? null : (
                        <LiveDetail count={liveCount} />
                    )
                ) : (
                    translate(DETAIL_KEY[health.kind])
                )}
            </div>

            <div className="poph-hm-agent__footer">
                {health.fix !== null ? (
                    <Link
                        className={`poph-hm-agent__fix poph-hm-agent__fix--${fixTone}`}
                        to={`/orgs/${encodeURIComponent(orgId)}/channels`}
                    >
                        {health.fix.kind === "connect"
                            ? translate("home.assistantFixConnect")
                            : translate("home.assistantFixReconnect", {
                                  channel:
                                      health.fix.channel === null
                                          ? ""
                                          : translate(CHANNEL_KEY[health.fix.channel]),
                              })}
                        <IconArrowRight size={11} aria-hidden="true" />
                    </Link>
                ) : (
                    <span className="poph-hm-agent__last">
                        {health.lastTestAt === null
                            ? translate("home.assistantNeverTested")
                            : translate("home.assistantLastTest", {
                                  when: shortAgo(health.lastTestAt),
                              })}
                    </span>
                )}
                <Link className="poph-hm-agent__test" to={`${base}/test-chat`}>
                    <IconPlay size={10} aria-hidden="true" />
                    {translate("home.assistantTest")}
                </Link>
            </div>
        </SofaCard>
    );
}
