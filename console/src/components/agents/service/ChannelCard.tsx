import {
    IconLink,
    IconPhone,
    SofaCard,
    SofaIcon,
    SofaStatusIndicator,
    SofaButton,
    type SofaIconProps,
    type SofaStatusTone,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";
import type { TranslationKey } from "../../../i18n/catalog";
import type { ChannelId, ChannelIntegration } from "./channels";

function IconGlobe(props: SofaIconProps) {
    return (
        <SofaIcon {...props}>
            <circle cx="12" cy="12" r="9" />
            <path d="M12 3a14.5 14.5 0 0 0 0 18 14.5 14.5 0 0 0 0-18" />
            <path d="M3 12h18" />
        </SofaIcon>
    );
}

const CHANNEL_NAME: Record<ChannelId, TranslationKey> = {
    whatsapp: "agentServiceTab.channelWhatsapp",
    site: "agentServiceTab.channelSite",
    element: "agentServiceTab.channelElement",
};

export type ChannelCardProps = {
    state: ChannelIntegration;
    onManage: () => void;
};

function statusOf(state: ChannelIntegration): { key: TranslationKey; tone: SofaStatusTone } {
    if (state.paused) return { key: "agentServiceTab.inactive", tone: "attention" };
    if (state.state === "connected") return { key: "agentServiceTab.connected", tone: "success" };
    if (state.state === "connecting") return { key: "agentServiceTab.connecting", tone: "attention" };
    if (state.state === "awaiting_scan") {
        return { key: "agentServiceTab.awaitingScan", tone: "attention" };
    }
    if (state.state === "other") return { key: "agentServiceTab.attention", tone: "attention" };
    return { key: "agentServiceTab.disconnected", tone: "muted" };
}

/**
 * One channel as a compact row: tinted icon, name over status, and a single
 * quiet action on the right (Connect / Configure, or Manage once it exists).
 */
export function ChannelCard({ state, onManage }: ChannelCardProps) {
    const { translate } = useI18n();
    const status = statusOf(state);
    const name = translate(CHANNEL_NAME[state.id]);
    const text =
        state.connected && state.identifier !== null
            ? translate("agentServiceTab.connectedWith", { identifier: state.identifier })
            : translate(status.key);

    const icon =
        state.id === "whatsapp" ? (
            <IconPhone size={16} aria-hidden="true" />
        ) : state.id === "site" ? (
            <IconGlobe size={16} aria-hidden="true" />
        ) : (
            <IconLink size={16} aria-hidden="true" />
        );

    const action =
        state.integration !== null
            ? "agentServiceTab.manage"
            : state.id === "element"
              ? "agentServiceTab.configure"
              : "agentServiceTab.connect";

    return (
        <SofaCard padding="none" className={`poph-svc__channel poph-svc__channel--${status.tone}`}>
            <span className="poph-svc__channel-icon" aria-hidden="true">
                {icon}
            </span>
            <span className="poph-svc__channel-info">
                <span className="poph-svc__channel-name">{name}</span>
                <SofaStatusIndicator tone={status.tone} className="poph-svc__channel-status">
                    <span title={text}>{text}</span>
                </SofaStatusIndicator>
            </span>
            <SofaButton
                variant="secondary"
                size="sm"
                className="poph-svc__channel-action"
                aria-label={`${translate(action)} ${name}`}
                onClick={onManage}
            >
                {translate(action)}
            </SofaButton>
        </SofaCard>
    );
}
