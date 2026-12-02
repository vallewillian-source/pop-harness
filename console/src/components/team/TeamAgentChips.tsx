import { useI18n } from "../../i18n";
import {
    departmentRoles,
    type DepartmentRow,
} from "./teamData";

export type TeamAgentChipsProps = {
    row: DepartmentRow;
    max?: number;
    advanced?: boolean;
};

export function TeamAgentChips({ row, max = 2, advanced = false }: TeamAgentChipsProps) {
    const { translate: t } = useI18n();

    if (row.agents.length === 0) {
        return <span className="poph-team-muted">{t("team.noAgents")}</span>;
    }

    const shown = row.agents.slice(0, max);
    const hidden = row.agents.length - shown.length;
    const roleParts: string[] = [];
    if (row.defaultAgents.length > 0) {
        roleParts.push(
            t(
                row.defaultAgents.length === 1
                    ? "team.roleDefaultShortOne"
                    : "team.roleDefaultShortMany",
                { count: row.defaultAgents.length },
            ),
        );
    }
    if (row.handoffAgents.length > 0) {
        roleParts.push(
            t(
                row.handoffAgents.length === 1
                    ? "team.roleHandoffShortOne"
                    : "team.roleHandoffShortMany",
                { count: row.handoffAgents.length },
            ),
        );
    }

    return (
        <span className="poph-team-users">
            <span className="poph-team-chips">
                {shown.map((agent) => {
                    const roles = departmentRoles(agent, row.department.id);
                    const role =
                        roles.isDefault && roles.isHandoff
                            ? t("team.agentRoleBoth")
                            : roles.isHandoff
                              ? t("team.agentRoleHandoff")
                              : t("team.agentRoleDefault");
                    const first = agent.name.trim().split(/\s+/)[0] ?? agent.name;
                    return (
                        <span
                            key={agent.id}
                            className="poph-team-chip"
                            title={`${agent.name} · ${role}`}
                        >
                            <span className="poph-team-chip__dot" aria-hidden="true" />
                            {first}
                        </span>
                    );
                })}
                {hidden > 0 && (
                    <span className="poph-team-chip poph-team-chip--more">+{hidden}</span>
                )}
            </span>
            <span className="poph-team-users__roles">
                {[
                    advanced
                        ? t(
                              row.agents.length === 1
                                  ? "team.agentsCountOne"
                                  : "team.agentsCountMany",
                              { count: row.agents.length },
                          )
                        : null,
                    ...roleParts,
                ]
                    .filter((part): part is string => part !== null)
                    .join(" · ")}
            </span>
        </span>
    );
}
