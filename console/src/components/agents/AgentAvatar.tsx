import { SofaAvatar, type SofaAvatarSize } from "@sofacoding/sofa-ui";
import { useAgentAvatarSource } from "../../api/agentAvatars";
import { agentRingAccent } from "./agentAvatarColors";

export type AgentAvatarProps = {
    name: string;
    className?: string;
    size?: SofaAvatarSize;
    orgId?: string;
    agentId?: string;
    avatarVersion?: string | null;
    src?: string | null;
    borderColor?: string | null;
    status?: "active" | "inactive";
};

export function AgentAvatar({
    name,
    className,
    size = 36,
    orgId = "",
    agentId = "",
    avatarVersion,
    src,
    borderColor,
    status,
}: AgentAvatarProps) {
    const explicit = src !== undefined;
    const cached = useAgentAvatarSource(orgId, agentId, explicit ? null : avatarVersion);
    const resolved = explicit ? src : cached;
    return (
        <SofaAvatar
            key={resolved ?? "initials"}
            className={className}
            name={name}
            size={size}
            src={resolved}
            accent={agentRingAccent(borderColor)}
            status={status}
        />
    );
}
