import { useNavigate } from "react-router-dom";
import {
    IconArrowRight,
    IconEye,
    IconMoreHorizontal,
    IconPlay,
    SofaAvatar,
    SofaButton,
    SofaCard,
    SofaMenu,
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
    meta: string;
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
                        {agent.description.trim() === "" ? translate("home.assistantRoleFallback") : agent.description}
                    </p>
                </div>
                <SofaMenu
                    align="end"
                    label={translate("home.assistantMore")}
                    items={[
                        {
                            id: "open",
                            label: translate("home.open"),
                            icon: <IconEye size={14} />,
                            onSelect: open,
                        },
                        {
                            id: "test",
                            label: translate("home.test"),
                            icon: <IconPlay size={14} />,
                            onSelect: test,
                        },
                    ]}
                    trigger={
                        <button
                            type="button"
                            className="poph-hm-agent__more"
                            aria-label={translate("home.assistantMore")}
                        >
                            <IconMoreHorizontal size={18} />
                        </button>
                    }
                />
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
            <p className="poph-hm-agent__meta">
                {notTested ? translate("home.assistantNotTestedTag") : meta}
            </p>
            <div className="poph-hm-agent__actions">
                <SofaButton
                    variant="secondary"
                    size="sm"
                    className="poph-hm-agent__open"
                    onClick={open}
                >
                    {translate("home.open")}
                </SofaButton>
                <button type="button" className="poph-hm-agent__test" onClick={test}>
                    {translate("home.test")}
                    <IconArrowRight size={11} />
                </button>
            </div>
        </SofaCard>
    );
}
