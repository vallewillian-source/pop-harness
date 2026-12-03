import type { Agente } from "../../api/agents";
import { deleteDepartment, type Departamento } from "../../api/structure";
import { useI18n } from "../../i18n";
import { DialogExclusion } from "../DialogExclusion";
import { departmentAgents, departmentRoles } from "./teamData";

export type DeleteDepartmentDialogProps = {
    open: boolean;
    orgId: string;
    department: Departamento | null;
    agents: Agente[] | null;
    onClose: () => void;
    onDeleted: () => void;
};

export function DeleteDepartmentDialog({
    open,
    orgId,
    department,
    agents,
    onClose,
    onDeleted,
}: DeleteDepartmentDialogProps) {
    const { translate: t } = useI18n();

    if (department === null) return null;

    const users = agents === null ? [] : departmentAgents(agents, department.id);
    const defaults = users.filter(
        (agent) => departmentRoles(agent, department.id).isDefault,
    );
    const handoffs = users.filter(
        (agent) => departmentRoles(agent, department.id).isHandoff,
    );

    const consequence =
        agents === null ? (
            <p className="poph-team-impact__text">{t("team.deleteCheckFailed")}</p>
        ) : users.length === 0 ? (
            <p className="poph-team-impact__text">{t("team.deleteNoAgents")}</p>
        ) : (
            <div className="poph-team-impact">
                <ul>
                    {defaults.length > 0 && (
                        <li>
                            {t("team.deleteDefaultLine", {
                                names: defaults.map((agent) => agent.name).join(", "),
                            })}
                        </li>
                    )}
                    {handoffs.length > 0 && (
                        <li>
                            {t("team.deleteHandoffLine", {
                                names: handoffs.map((agent) => agent.name).join(", "),
                            })}
                        </li>
                    )}
                </ul>
                <p className="poph-team-impact__text">{t("team.deleteAfter")}</p>
            </div>
        );

    return (
        <DialogExclusion
            opened={open}
            onClose={onClose}
            title={t("team.deleteTitle")}
            descricao={t("team.deleteDescription", { name: department.name })}
            resource={department.name}
            labelResource={t("team.deleteResourceLabel")}
            labelConfirm={t("team.deleteConfirm")}
            consequencia={consequence}
            onConfirm={async () => {
                await deleteDepartment(orgId, department.id);
            }}
            onDelete={onDeleted}
        />
    );
}
