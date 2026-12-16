import { createColumnHelper } from "@tanstack/react-table";
import {
    IconCopy,
    IconMoreHorizontal,
    IconPencil,
    IconTrash,
    SofaButton,
    SofaEmptyState,
    SofaIconButton,
    SofaMenu,
    SofaStatusIndicator,
    SofaTable,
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

const column = createColumnHelper<DepartmentRow>();

export type TeamTableProps = {
    rows: DepartmentRow[];
    advanced: boolean;
    footer: string;
    onOpen: (row: DepartmentRow) => void;
    onCopy: (row: DepartmentRow) => void;
    onArchive: (row: DepartmentRow) => void;
    onDelete: (row: DepartmentRow) => void;
    onClearFilters: () => void;
};

export function TeamTable({
    rows,
    advanced,
    footer,
    onOpen,
    onCopy,
    onArchive,
    onDelete,
    onClearFilters,
}: TeamTableProps) {
    const { translate: t } = useI18n();

    const columns = [
        column.accessor((row) => row.department.name, {
            id: "name",
            header: t("team.columnDepartment"),
            size: 240,
            cell: (info) => {
                const row = info.row.original;
                return (
                    <div className="poph-team-cell">
                        <DepartmentAvatar
                            id={row.department.id}
                            name={row.department.name}
                            size={30}
                        />
                        <span className="poph-team-cell__texts">
                            <span className="poph-team-cell__title">
                                {row.department.name}
                            </span>
                            {advanced && (
                                <span className="poph-team-mono">
                                    {shortId(row.department.id)}
                                </span>
                            )}
                        </span>
                    </div>
                );
            },
        }),
        column.accessor((row) => row.department.description, {
            id: "description",
            header: t("team.columnDescription"),
            size: 300,
            cell: (info) => (
                <span className="poph-team-text--wrap">
                    {info.getValue().trim() === ""
                        ? t("team.noDescription")
                        : info.getValue()}
                </span>
            ),
        }),
        column.accessor((row) => row.agents.length, {
            id: "agents",
            header: t("team.columnAgents"),
            size: 250,
            cell: (info) => (
                <TeamAgentChips row={info.row.original} advanced={advanced} />
            ),
        }),
        column.accessor((row) => row.department.status, {
            id: "status",
            header: t("team.columnStatus"),
            size: 120,
            cell: (info) => (
                <SofaStatusIndicator tone={statusTone(info.getValue())}>
                    {t(statusLabelKey(info.getValue()))}
                </SofaStatusIndicator>
            ),
        }),
        ...(advanced
            ? [
                  column.accessor((row) => row.department.version, {
                      id: "version",
                      header: t("team.columnVersion"),
                      size: 90,
                      cell: (info) => (
                          <span className="poph-team-mono">v{info.getValue()}</span>
                      ),
                  }),
              ]
            : []),
        column.display({
            id: "actions",
            header: t("team.columnActions"),
            size: 150,
            cell: (info) => {
                const row = info.row.original;
                const department = row.department;
                const archived = department.status === "archived";
                return (
                    <div
                        className="poph-team-actions"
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
                                    className="poph-team-more"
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
                );
            },
        }),
    ];

    return (
        <SofaTable
            className="poph-team-table"
            label={t("team.tableLabel")}
            columns={columns}
            data={rows}
            getRowId={(row) => row.department.id}
            onRowClick={(row) => onOpen(row)}
            empty={
                <SofaEmptyState
                    title={t("team.filteredTitle")}
                    description={t("team.filteredBody")}
                    action={
                        <SofaButton variant="secondary" size="sm" onClick={onClearFilters}>
                            {t("team.clearFilters")}
                        </SofaButton>
                    }
                />
            }
            footerMeta={() => footer}
            footer={<span className="poph-team-table__hint">{t("team.tableHint")}</span>}
        />
    );
}
