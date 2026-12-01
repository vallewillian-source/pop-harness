import { useAgentWorkspace } from "../../components/agents/agentData";

export function AgentSpeech() {
    const { agent } = useAgentWorkspace();
    return <div className="poph-agent-placeholder">{agent?.name}</div>;
}
