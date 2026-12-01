import { useParams } from "react-router-dom";
import { useAgentsOverview } from "../../components/agents/agentData";

export function AgentsList() {
    const { orgId = "" } = useParams();
    const { agents, loading } = useAgentsOverview(orgId);
    return <div className="poph-agent-placeholder">{loading ? "…" : agents.length}</div>;
}
