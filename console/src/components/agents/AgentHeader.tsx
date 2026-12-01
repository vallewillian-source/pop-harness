import { useState } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import {
    IconArrowLeft,
    IconChevronDown,
    IconCopy,
    IconMoreHorizontal,
    IconPause,
    IconPlay,
    IconTrash,
    SofaButton,
    SofaConfirmDialog,
    SofaIconButton,
    SofaMenu,
    SofaStatusIndicator,
    SofaTabSwitcher,
} from "@sofacoding/sofa-ui";
import { deleteAgent, updateAgent } from "../../api/agents";
import { useI18n } from "../../i18n";
import { useConsoleMode } from "../shell/mode";
import { agentChannel, channelLabel, useAgentWorkspace } from "./agentData";
import {
    AGENT_TABS,
    agentTabFromPath,
    agentTabPath,
    agentsPath,
    type AgentTabId,
} from "./agentRoutes";
import "../../styles/agent-shell.css";

function languageLabel(language: string | undefined): "agentHeader.languagePortuguese" | "agentHeader.languageEnglish" | "agentHeader.languageSpanish" {
    if (language === "en") return "agentHeader.languageEnglish";
    if (language === "es") return "agentHeader.languageSpanish";
    return "agentHeader.languagePortuguese";
}

function statusKey(status: string): "agentHeader.statusActive" | "agentHeader.statusInactive" | "agentHeader.statusArchived" {
    if (status === "archived") return "agentHeader.statusArchived";
    if (status === "active") return "agentHeader.statusActive";
    return "agentHeader.statusInactive";
}

function statusTone(status: string): "success" | "attention" | "muted" {
    if (status === "active") return "success";
    if (status === "archived") return "muted";
    return "attention";
}

export function AgentHeader() {
    const {
        orgId,
        agentId,
        org,
        agent,
        agents,
        instructions,
        integrations,
        replaceAgent,
    } = useAgentWorkspace();
    const { advanced } = useConsoleMode();
    const { translate } = useI18n();
    const navigate = useNavigate();
    const { pathname } = useLocation();
    const [confirmDelete, setConfirmDelete] = useState(false);
    const [deleting, setDeleting] = useState(false);
    const [busy, setBusy] = useState(false);
    const [actionError, setActionError] = useState("");
    const [copied, setCopied] = useState(false);

    if (agent === null) return null;

    const activeTab = agentTabFromPath(pathname);
    const tabs = AGENT_TABS.filter((tab) => !tab.advancedOnly || advanced).map((tab) => ({
        id: tab.id,
        label: translate(tab.labelKey),
    }));
    const integration = agentChannel(integrations);
    const channel = channelLabel(integration);
    const language = languageLabel(instructions?.structured.tone.language);
    const description = agent.description.trim();
    const base = `/orgs/${encodeURIComponent(orgId)}/agents/${encodeURIComponent(agentId)}`;

    const changeTab = (id: string) => {
        navigate(agentTabPath(orgId, agentId, id as AgentTabId));
    };

    const switchAgent = (nextId: string) => {
        navigate(agentTabPath(orgId, nextId, activeTab));
    };

    const copyId = () => {
        if (typeof navigator === "undefined" || !navigator.clipboard?.writeText) return;
        navigator.clipboard.writeText(agent.id).then(
            () => {
                setCopied(true);
                window.setTimeout(() => setCopied(false), 2000);
            },
            () => setCopied(false),
        );
    };

    const togglePause = async () => {
        if (busy) return;
        setBusy(true);
        setActionError("");
        try {
            const next = await updateAgent(orgId, agentId, agent.version, {
                status: agent.status === "active" ? "inactive" : "active",
            });
            replaceAgent(next);
        } catch (failure) {
            setActionError(failure instanceof Error ? failure.message : "");
        } finally {
            setBusy(false);
        }
    };

    const remove = async () => {
        if (deleting) return;
        setDeleting(true);
        setActionError("");
        try {
            await deleteAgent(orgId, agentId);
            navigate(agentsPath(orgId), { replace: true });
        } catch (failure) {
            setActionError(failure instanceof Error ? failure.message : "");
            setDeleting(false);
            setConfirmDelete(false);
        }
    };

    return (
        <header className="poph-ag">
            <div className="poph-ag__top">
                <div className="poph-ag__identity">
                    <span className="poph-ag__avatar" aria-hidden="true">
                        <span className="poph-ag__avatar-inner">
                            {agent.name.trim().charAt(0).toLocaleUpperCase()}
                        </span>
                    </span>
                    <div className="poph-ag__texts">
                        <span className="poph-ag__eyebrow">
                            {translate("agentHeader.eyebrow", { org: org?.name ?? "" })}
                        </span>
                        <div className="poph-ag__titleline">
                            <h1 className="poph-ag__name">{agent.name}</h1>
                            <SofaMenu
                                align="start"
                                label={translate("agentHeader.switchAgents")}
                                items={agents.map((item) => ({
                                    id: item.id,
                                    label: item.name,
                                    disabled: item.id === agent.id,
                                    onSelect: () => switchAgent(item.id),
                                }))}
                                trigger={
                                    <button type="button" className="poph-ag__switch">
                                        <span>{translate("agentHeader.switch")}</span>
                                        <IconChevronDown size={12} aria-hidden="true" />
                                    </button>
                                }
                            />
                            <SofaStatusIndicator
                                tone={statusTone(agent.status)}
                                className="poph-ag__status"
                            >
                                {translate(statusKey(agent.status))}
                            </SofaStatusIndicator>
                            {channel !== null && (
                                <span className="poph-ag__channel">{channel.toLocaleUpperCase()}</span>
                            )}
                        </div>
                        <p className="poph-ag__description">
                            {description === ""
                                ? translate("agentHeader.descriptionOnly", {
                                      language: translate(language),
                                  })
                                : translate("agentHeader.description", {
                                      description,
                                      language: translate(language),
                                  })}
                        </p>
                    </div>
                </div>
                <div className="poph-ag__actions">
                    <SofaButton
                        variant="subtle"
                        size="sm"
                        icon={<IconArrowLeft size={14} aria-hidden="true" />}
                        onClick={() => navigate(agentsPath(orgId))}
                    >
                        {translate("agentHeader.back")}
                    </SofaButton>
                    <SofaButton
                        variant="secondary"
                        size="sm"
                        icon={<IconPlay size={14} aria-hidden="true" />}
                        onClick={() => navigate(`${base}/test-chat`)}
                    >
                        {translate("agentHeader.testCta")}
                    </SofaButton>
                    <SofaMenu
                        align="end"
                        label={translate("agentHeader.more")}
                        items={[
                            {
                                id: "test",
                                label: translate("agentHeader.menuTest"),
                                icon: <IconPlay size={14} />,
                                onSelect: () => navigate(`${base}/test-chat`),
                            },
                            {
                                id: "pause",
                                label: translate(
                                    agent.status === "active"
                                        ? "agentHeader.menuPause"
                                        : "agentHeader.menuActivate",
                                ),
                                icon:
                                    agent.status === "active" ? (
                                        <IconPause size={14} />
                                    ) : (
                                        <IconPlay size={14} />
                                    ),
                                disabled: busy,
                                onSelect: () => void togglePause(),
                            },
                            {
                                id: "copy",
                                label: translate("agentHeader.menuCopyId"),
                                icon: <IconCopy size={14} />,
                                onSelect: copyId,
                            },
                            {
                                id: "delete",
                                label: translate("agentHeader.menuDelete"),
                                icon: <IconTrash size={14} />,
                                danger: true,
                                onSelect: () => setConfirmDelete(true),
                            },
                        ]}
                        trigger={
                            <SofaIconButton
                                label={translate("agentHeader.more")}
                                size={32}
                                className="poph-ag__more"
                            >
                                <IconMoreHorizontal size={15} aria-hidden="true" />
                            </SofaIconButton>
                        }
                    />
                </div>
            </div>
            <SofaTabSwitcher
                tabs={tabs}
                value={activeTab}
                onChange={changeTab}
                label={translate("agentHeader.tabsLabel")}
                className="poph-ag__tabs"
            />
            {actionError !== "" && (
                <p className="poph-ag__error" role="alert">
                    {actionError}
                </p>
            )}
            <span className="poph-ag__sr" role="status" aria-live="polite">
                {copied ? agent.id : ""}
            </span>
            <SofaConfirmDialog
                open={confirmDelete}
                onOpenChange={(open) => {
                    if (!deleting) setConfirmDelete(open);
                }}
                title={translate("agentHeader.deleteTitle", { name: agent.name })}
                description={translate("agentHeader.deleteBody")}
                confirmLabel={translate("agentHeader.deleteConfirm")}
                cancelLabel={translate("common.cancel")}
                closeLabel={translate("agentHeader.deleteClose")}
                onConfirm={() => void remove()}
                loading={deleting}
            />
        </header>
    );
}
