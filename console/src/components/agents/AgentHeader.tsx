import { useState } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import {
    IconArrowLeft,
    IconChevronDown,
    IconCopy,
    IconMoreHorizontal,
    IconPause,
    IconPencil,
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
import { useSession } from "../../session/Session";
import { PageHeader } from "../../ui/PageHeader";
import { useConsoleMode } from "../shell/mode";
import { AgentAvatar } from "./AgentAvatar";
import { AgentAvatarModal } from "./AgentAvatarModal";
import { agentChannel, channelLabel, useAgentWorkspace } from "./agentData";
import {
    AGENT_TABS,
    agentTabFromPath,
    agentTabPath,
    agentsPath,
    type AgentTabId,
} from "./agentRoutes";
import "../../styles/agent-shell.css";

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
        agent,
        agents,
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
    const [avatarOpen, setAvatarOpen] = useState(false);
    const { canWrite } = useSession();

    if (agent === null) return null;

    const activeTab = agentTabFromPath(pathname);
    const tabs = AGENT_TABS.filter((tab) => !tab.advancedOnly || advanced).map((tab) => ({
        id: tab.id,
        label: translate(tab.labelKey),
    }));
    const integration = agentChannel(integrations);
    const channel = channelLabel(integration);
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

    const switcher =
        agents.length > 1 ? (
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
                    <SofaIconButton
                        label={translate("agentHeader.switchAgents")}
                        size={28}
                        className="poph-ag__switch"
                    >
                        <IconChevronDown size={16} aria-hidden="true" />
                    </SofaIconButton>
                }
            />
        ) : null;

    return (
        <>
            <PageHeader
                className="poph-ag"
                leading={
                    canWrite ? (
                        <button
                            type="button"
                            className="poph-ag__avatar-trigger"
                            aria-label={translate("agentAvatar.editTrigger", { name: agent.name })}
                            onClick={() => setAvatarOpen(true)}
                        >
                            <span className="poph-ag__avatar-wrap">
                                <AgentAvatar
                                    className="poph-ag__avatar"
                                    name={agent.name.trim().split(/\s+/)[0] ?? agent.name}
                                    size={36}
                                    orgId={orgId}
                                    agentId={agent.id}
                                    avatarVersion={agent.avatar_version}
                                    borderColor={agent.avatar_border_color}
                                />
                                <span className="poph-ag__avatar-scrim" aria-hidden="true">
                                    <IconPencil size={14} aria-hidden="true" />
                                </span>
                                <span className="poph-ag__avatar-badge" aria-hidden="true">
                                    <IconPencil size={10} aria-hidden="true" />
                                </span>
                            </span>
                        </button>
                    ) : (
                        <AgentAvatar
                            className="poph-ag__avatar"
                            name={agent.name.trim().split(/\s+/)[0] ?? agent.name}
                            size={36}
                            orgId={orgId}
                            agentId={agent.id}
                            avatarVersion={agent.avatar_version}
                            borderColor={agent.avatar_border_color}
                        />
                    )
                }
                title={agent.name}
                titleAddon={switcher}
                meta={
                    <span className="poph-ag__state">
                        <SofaStatusIndicator tone={statusTone(agent.status)} className="poph-ag__status">
                            {translate(statusKey(agent.status))}
                        </SofaStatusIndicator>
                        {channel !== null && (
                            <>
                                <span className="poph-ag__dot" aria-hidden="true">
                                    ·
                                </span>
                                <span className="poph-ag__channel">{channel}</span>
                            </>
                        )}
                    </span>
                }
                actions={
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
                            className="poph-page-header__secondary"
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
                }
                tabs={
                    <SofaTabSwitcher
                        tabs={tabs}
                        value={activeTab}
                        onChange={changeTab}
                        label={translate("agentHeader.tabsLabel")}
                    />
                }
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
            {canWrite && (
                <AgentAvatarModal
                    open={avatarOpen}
                    orgId={orgId}
                    agent={agent}
                    onClose={() => setAvatarOpen(false)}
                    onSaved={replaceAgent}
                />
            )}
        </>
    );
}
