import { createColumnHelper } from "@tanstack/react-table";
import {
    IconCopy,
    IconMoreHorizontal,
    IconPencil,
    IconRefresh,
    IconTrash,
    SofaButton,
    SofaEmptyState,
    SofaIconButton,
    SofaMenu,
    SofaStatusIndicator,
    SofaTable,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { IconArchive } from "../shell/icons";
import { relativeTime } from "../agents/knowledge/format";
import { AgentChips } from "./AgentChips";
import { shortId, type KnowledgeRow } from "./libraryData";
import { groupStatusKey, groupStatusTone } from "./libraryLabels";

const column = createColumnHelper<KnowledgeRow>();

export type GroupsTableProps = {
    orgId: string;
    rows: KnowledgeRow[];
    totalGroups: number;
    totalSnippets: number;
    advanced: boolean;
    onOpen: (row: KnowledgeRow) => void;
    onEdit: (row: KnowledgeRow) => void;
    onCopy: (row: KnowledgeRow) => void;
    onArchive: (row: KnowledgeRow) => void;
    onReindex: (row: KnowledgeRow) => void;
    onDelete: (row: KnowledgeRow) => void;
    onClearFilters: () => void;
};

export function GroupsTable({
    orgId,
    rows,
    totalGroups,
    totalSnippets,
    advanced,
    onOpen,
    onEdit,
    onCopy,
    onArchive,
    onReindex,
    onDelete,
    onClearFilters,
}: GroupsTableProps) {
    const { translate: t } = useI18n();

    const columns = [
        column.accessor((row) => row.group.name, {
            id: "name",
            header: t("library.columnName"),
            size: 330,
            cell: (info) => {
                const row = info.row.original;
                return (
                    <div className="poph-klib-table__name">
                        <span className="poph-klib-table__title">{row.group.name}</span>
                        {row.group.description !== "" && (
                            <span className="poph-klib-table__description">
                                {row.group.description}
                            </span>
                        )}
                    </div>
                );
            },
        }),
        column.accessor((row) => row.snippets, {
            id: "snippets",
            header: t("library.columnSnippets"),
            size: 90,
            cell: (info) => (
                <span className="poph-klib-table__text">
                    {t(
                        info.getValue() === 1
                            ? "library.summarySnippetsOne"
                            : "library.summarySnippetsMany",
                        { count: info.getValue() },
                    )}
                </span>
            ),
        }),
        column.accessor((row) => row.group.agents ?? [], {
            id: "usedBy",
            header: t("library.columnUsedBy"),
            size: 210,
            cell: (info) => (
                <AgentChips
                    orgId={orgId}
                    agents={info.row.original.agents}
                    max={2}
                    quiet
                />
            ),
        }),
        column.accessor((row) => row.group.status, {
            id: "status",
            header: t("library.columnStatus"),
            size: 120,
            cell: (info) => (
                <SofaStatusIndicator tone={groupStatusTone(info.getValue())}>
                    {t(groupStatusKey(info.getValue()))}
                </SofaStatusIndicator>
            ),
        }),
        column.accessor((row) => row.group.updated_at, {
            id: "updated",
            header: t("library.columnUpdated"),
            size: 110,
            cell: (info) => (
                <span className="poph-klib-table__text">
                    {relativeTime(info.getValue(), t)}
                </span>
            ),
        }),
        ...(advanced
            ? [
                  column.accessor((row) => row.group.id, {
                      id: "id",
                      header: t("library.columnId"),
                      size: 190,
                      cell: (info) => (
                          <span
                              className="poph-klib-table__mono"
                              title={info.getValue()}
                          >
                              {shortId(info.getValue())} · v
                              {info.row.original.group.version}
                          </span>
                      ),
                  }),
              ]
            : []),
        column.display({
            id: "actions",
            header: t("library.columnActions"),
            size: 168,
            cell: (info) => {
                const row = info.row.original;
                const archived = row.group.status === "archived";
                return (
                    <div
                        className="poph-klib-table__actions"
                        onClick={(event) => event.stopPropagation()}
                    >
                        <SofaButton
                            variant="secondary"
                            size="sm"
                            onClick={() => onOpen(row)}
                        >
                            {t("library.tableOpen")}
                        </SofaButton>
                        <SofaIconButton
                            label={t("library.snippetEdit", { title: row.group.name })}
                            size={28}
                            onClick={() => onEdit(row)}
                        >
                            <IconPencil size={14} aria-hidden="true" />
                        </SofaIconButton>
                        <SofaMenu
                            label={t("library.groupActions", { name: row.group.name })}
                            align="end"
                            items={[
                                ...(advanced
                                    ? [
                                          {
                                              id: "reindex",
                                              label: t("library.groupReindex"),
                                              icon: (
                                                  <IconRefresh
                                                      size={15}
                                                      aria-hidden="true"
                                                  />
                                              ),
                                              onSelect: () => onReindex(row),
                                          },
                                          {
                                              id: "copy",
                                              label: t("library.groupCopyId"),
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
                                                  ? t("library.groupUnarchive")
                                                  : t("library.groupArchive"),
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
                                    label: t("library.groupDelete"),
                                    icon: <IconTrash size={15} aria-hidden="true" />,
                                    danger: true,
                                    onSelect: () => onDelete(row),
                                },
                            ]}
                            trigger={
                                <SofaIconButton
                                    label={t("library.groupActions", {
                                        name: row.group.name,
                                    })}
                                    size={28}
                                >
                                    <IconMoreHorizontal size={16} aria-hidden="true" />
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
            className="poph-klib-table"
            label={t("library.tableLabel")}
            columns={columns}
            data={rows}
            getRowId={(row) => row.group.id}
            onRowClick={onOpen}
            empty={
                <SofaEmptyState
                    title={t("library.tableEmpty")}
                    action={
                        <SofaButton variant="secondary" size="sm" onClick={onClearFilters}>
                            {t("library.clearFilters")}
                        </SofaButton>
                    }
                />
            }
            footerMeta={() =>
                t("library.tableEnd", {
                    shown: rows.length,
                    total: totalGroups,
                    snippets: totalSnippets,
                })
            }
            footer={
                <span className="poph-klib-table__hint">{t("library.tableHint")}</span>
            }
        />
    );
}
