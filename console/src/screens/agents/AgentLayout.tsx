import { useEffect } from "react";
import { Outlet, useLocation, useParams } from "react-router-dom";
import { SofaErrorState, SofaSkeleton } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { AgentHeader } from "../../components/agents/AgentHeader";
import {
    AgentWorkspaceProvider,
    useAgentWorkspaceData,
} from "../../components/agents/agentData";
import { agentTabFromPath } from "../../components/agents/agentRoutes";
import { useConsoleMode } from "../../components/shell/mode";
import "../../styles/agent-shell.css";

export function AgentLayout() {
    const { orgId = "", agentId = "" } = useParams();
    const { translate } = useI18n();
    const { pathname } = useLocation();
    const { advanced, setMode } = useConsoleMode();
    const activeTab = agentTabFromPath(pathname);
    const workspace = useAgentWorkspaceData(orgId, agentId);

    useEffect(() => {
        if (activeTab === "advanced" && !advanced) setMode("advanced");
    }, [activeTab, advanced, setMode]);

    if (workspace.loading) {
        return (
            <div className="poph-agent">
                <div className="poph-agent__skeleton-head">
                    <SofaSkeleton width={44} height={44} />
                    <div className="poph-agent__skeleton-text">
                        <SofaSkeleton width={160} height={12} />
                        <SofaSkeleton width={240} height={24} />
                        <SofaSkeleton width={320} height={12} />
                    </div>
                </div>
                <SofaSkeleton lines={6} />
            </div>
        );
    }

    if (workspace.error !== null || workspace.agent === null) {
        return (
            <div className="poph-agent poph-agent--error">
                <SofaErrorState
                    title={translate("agentHeader.loadError")}
                    retry={{
                        label: translate("agentHeader.loadRetry"),
                        onClick: workspace.reload,
                    }}
                />
            </div>
        );
    }

    return (
        <AgentWorkspaceProvider value={workspace}>
            <div className="poph-agent">
                <AgentHeader />
                <Outlet />
            </div>
        </AgentWorkspaceProvider>
    );
}
