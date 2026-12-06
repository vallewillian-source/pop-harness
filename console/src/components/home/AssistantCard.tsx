import { useNavigate } from "react-router-dom";
import {
    IconArrowRight,
    SofaAvatar,
    SofaButton,
    SofaCard,
    SofaSkeleton,
    SofaStatusIndicator,
    SofaTag,
} from "@sofacoding/sofa-ui";
import type { Agent } from "../../api/agents";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";

export type AssistantCardProps = {
    orgId: string;
    agent: Agent;
    channel: string | null;
    meta: string | null;
    notTested: boolean;
};

const STATUS_TONE: Record<string, "success" | "danger" | "muted"> = {
    active: "success",
    inactive: "muted",
    archived: "muted",
};

const STATUS_KEY: Record<string, TranslationKey> = {
    active: "home.statusActive",
    inactive: "home.statusInactive",
    archived: "home.statusArchived",
};

export function AssistantCard({ orgId, agent, channel, meta, notTested }: AssistantCardProps) {
    const { translate } = useI18n();
    const navigate = useNavigate();
    const base = `/orgs/${encodeURIComponent(orgId)}/agents/${encodeURIComponent(agent.id)}`;
    const open = () => navigate(`${base}/instructions`);
    const test = () => navigate(`${base}/test-chat`);
    const tone = STATUS_TONE[agent.status] ?? "muted";
    const status = STATUS_KEY[agent.status] ?? "home.statusInactive";

    return (
        <SofaCard padding="none" className="poph-hm-agent">
            <div className="poph-hm-agent__head">
                <SofaAvatar
                    className="poph-hm-agent__avatar"
                    name={agent.name.split(" ")[0] ?? agent.name}
                    size={36}
                />
                <div className="poph-hm-agent__identity">
                    <h3 className="poph-hm-agent__name">{agent.name}</h3>
                    <p className="poph-hm-agent__role">
                        {agent.description.trim() === ""
                            ? translate("home.assistantRoleFallback")
                            : agent.description}
                    </p>
                </div>
            </div>
            <div className="poph-hm-agent__status">
                <SofaStatusIndicator tone={tone} className="poph-hm-agent__state">
                    {translate(status)}
                </SofaStatusIndicator>
                <SofaTag
                    tier="quiet"
                    className={`poph-hm-agent__channel${channel === null ? " poph-hm-agent__channel--none" : ""}`}
                >
                    {channel ?? translate("home.assistantNoChannel")}
                </SofaTag>
            </div>
            <div className="poph-hm-agent__meta">
                {notTested
                    ? translate("home.assistantNotTestedTag")
                    : meta === null
                      ? <SofaSkeleton width={155} height={15} />
                      : meta}
            </div>
            <div className="poph-hm-agent__actions">
                <SofaButton
                    variant="secondary"
                    size="sm"
                    className="poph-hm-agent__open"
                    onClick={open}
                >
                    {translate("home.assistantConfigure")}
                </SofaButton>
                <button type="button" className="poph-hm-agent__test" onClick={test}>
                    {translate("home.assistantTest")}
                    <IconArrowRight size={11} />
                </button>
            </div>
        </SofaCard>
    );
}
