import {
    IconCopy,
    IconMoreHorizontal,
    IconPencil,
    IconTrash,
    SofaButton,
    SofaIconButton,
    SofaMenu,
    SofaStatusIndicator,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { DepartmentAvatar } from "../departments/DepartmentAvatar";
import { IconArchive } from "../shell/icons";
import { TeamAgentChips } from "./TeamAgentChips";
import {
    shortId,
    statusLabelKey,
    statusTone,
    type DepartmentRow,
} from "./teamData";

export type TeamCardsProps = {
    rows: DepartmentRow[];
    advanced: boolean;
    onOpen: (row: DepartmentRow) => void;
    onCopy: (row: DepartmentRow) => void;
    onArchive: (row: DepartmentRow) => void;
    onDelete: (row: DepartmentRow) => void;
};

export function TeamCards({
    rows,
    advanced,
    onOpen,
    onCopy,
    onArchive,
    onDelete,
}: TeamCardsProps) {
    const { translate: t } = useI18n();

    return (
        <div className="poph-team-cards">
            {rows.map((row) => {
                const department = row.department;
                const archived = department.status === "archived";
                return (
                    <article
                        key={department.id}
                        className="poph-team-card"
                        tabIndex={0}
                        onClick={() => onOpen(row)}
                        onKeyDown={(event) => {
                            if (event.target !== event.currentTarget) return;
                            if (event.key === "Enter" || event.key === " ") {
                                event.preventDefault();
                                onOpen(row);
                            }
                        }}
                    >
                        <div className="poph-team-card__top">
                            <div className="poph-team-card__identity">
                                <DepartmentAvatar
                                    id={department.id}
                                    name={department.name}
                                    size={30}
                                />
                                <div className="poph-team-card__texts">
                                    <h2 className="poph-team-card__title">
                                        {department.name}
                                    </h2>
                                    {advanced && (
                                        <span className="poph-team-mono">
                                            {shortId(department.id)} · v
                                            {department.version}
                                        </span>
                                    )}
                                </div>
                            </div>
                            <SofaStatusIndicator tone={statusTone(department.status)}>
                                {t(statusLabelKey(department.status))}
                            </SofaStatusIndicator>
                        </div>
                        {department.description !== "" && (
                            <p className="poph-team-card__description">
                                {department.description}
                            </p>
                        )}
                        <div className="poph-team-card__agents">
                            <TeamAgentChips row={row} advanced={advanced} />
                        </div>
                        <div
                            className="poph-team-card__foot"
                            onClick={(event) => event.stopPropagation()}
                        >
                            <SofaButton
                                variant="secondary"
                                size="sm"
                                aria-label={t("team.editDepartment")}
                                onClick={() => onOpen(row)}
                            >
                                {t("team.edit")}
                            </SofaButton>
                            <SofaMenu
                                align="end"
                                label={t("team.rowActions", { name: department.name })}
                                items={[
                                    {
                                        id: "edit",
                                        label: t("team.editDepartment"),
                                        icon: <IconPencil size={15} aria-hidden="true" />,
                                        onSelect: () => onOpen(row),
                                    },
                                    ...(advanced
                                        ? [
                                              {
                                                  id: "copy",
                                                  label: t("team.copyId"),
                                                  icon: (
                                                      <IconCopy
                                                          size={15}
                                                          aria-hidden="true"
                                                      />
                                                  ),
                                                  onSelect: () => onCopy(row),
                                              },
                                              {
                                                  id: "archive",
                                                  label: archived
                                                      ? t("team.unarchiveDepartment")
                                                      : t("team.archiveDepartment"),
                                                  icon: (
                                                      <IconArchive
                                                          size={15}
                                                          aria-hidden="true"
                                                      />
                                                  ),
                                                  onSelect: () => onArchive(row),
                                              },
                                          ]
                                        : []),
                                    {
                                        id: "delete",
                                        label: t("team.deleteDepartment"),
                                        icon: <IconTrash size={15} aria-hidden="true" />,
                                        danger: true,
                                        onSelect: () => onDelete(row),
                                    },
                                ]}
                                trigger={
                                    <SofaIconButton
                                        label={t("team.rowActions", {
                                            name: department.name,
                                        })}
                                        size={32}
                                    >
                                        <IconMoreHorizontal
                                            size={16}
                                            aria-hidden="true"
                                        />
                                    </SofaIconButton>
                                }
                            />
                        </div>
                    </article>
                );
            })}
        </div>
    );
}
