import { useAgentWorkspace } from "../../components/agents/agentData";

export function AgentKnowledgeTab() {
    const { groups } = useAgentWorkspace();
    return <div className="poph-agent-placeholder">{groups.length}</div>;
}
