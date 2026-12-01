import { useAgentWorkspace } from "../../components/agents/agentData";

export function AgentFilesTab() {
    const { files } = useAgentWorkspace();
    return <div className="poph-agent-placeholder">{files.length}</div>;
}
