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
    onTest: () => void;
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

export function ChannelCard({ state, onManage, onTest }: ChannelCardProps) {
    const { translate } = useI18n();
    const status = statusOf(state);
    const base = translate(status.key);
    const withIdentifier =
        state.connected && state.identifier !== null
            ? translate("agentServiceTab.connectedWith", { identifier: state.identifier })
            : base;
    const text =
        state.id === "element"
            ? translate("agentServiceTab.statusWithMirror", {
                  status: withIdentifier,
                  mirror: translate("agentServiceTab.elementMirror"),
              })
            : withIdentifier;

    const icon =
        state.id === "whatsapp" ? (
            <IconPhone size={18} aria-hidden="true" />
        ) : state.id === "site" ? (
            <IconGlobe size={18} aria-hidden="true" />
        ) : (
            <IconLink size={18} aria-hidden="true" />
        );

    const connectLabel =
        state.id === "element" ? "agentServiceTab.configure" : "agentServiceTab.connect";

    return (
        <SofaCard className="poph-svc__channel">
            <div className="poph-svc__channel-top">
                <span
                    className={
                        state.connected
                            ? "poph-svc__channel-icon poph-svc__channel-icon--on"
                            : "poph-svc__channel-icon"
                    }
                    aria-hidden="true"
                >
                    {icon}
                </span>
                <span className="poph-svc__channel-info">
                    <span className="poph-svc__channel-name">{translate(CHANNEL_NAME[state.id])}</span>
                    <SofaStatusIndicator tone={status.tone} className="poph-svc__channel-status">
                        {text}
                    </SofaStatusIndicator>
                </span>
            </div>
            <div className="poph-svc__channel-actions">
                {state.integration === null ? (
                    <SofaButton variant="primary" size="sm" onClick={onManage}>
                        {translate(connectLabel)}
                    </SofaButton>
                ) : (
                    <>
                        <SofaButton variant="secondary" size="sm" onClick={onManage}>
                            {translate("agentServiceTab.manage")}
                        </SofaButton>
                        <SofaButton variant="subtle" size="sm" onClick={onTest}>
                            {translate("agentServiceTab.test")}
                        </SofaButton>
                    </>
                )}
            </div>
        </SofaCard>
    );
}
