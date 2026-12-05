import type { Agent } from "../../api/agents";
import { deleteDepartment, type Department } from "../../api/structure";
import { useAffordance } from "../../assistant";
import { useI18n } from "../../i18n";
import { DialogExclusion } from "../DialogExclusion";
import { departmentAgents, departmentRoles } from "./teamData";

export type DeleteDepartmentDialogProps = {
    open: boolean;
    orgId: string;
    department: Department | null;
    agents: Agent[] | null;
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

    useAffordance({
        id: "team.delete_confirm",
        kind: "commit",
        label: t("team.deleteConfirm"),
        summary: t("team.deleteConfirm"),
        visible: open && department !== null,
        commit: { risk: "R3", destructive: true },
    });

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
            description={t("team.deleteDescription", { name: department.name })}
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
