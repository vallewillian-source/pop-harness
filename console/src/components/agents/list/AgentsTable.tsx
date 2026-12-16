import { Link, useNavigate } from "react-router-dom";
import {
    IconCopy,
    IconMoreHorizontal,
    IconPause,
    IconPlay,
    IconSliders,
    IconTrash,
    SofaButton,
    SofaEmptyState,
    SofaIconButton,
    SofaMenu,
    SofaSkeleton,
    SofaStatusIndicator,
    SofaTypeChip,
} from "@sofacoding/sofa-ui";
import type { Agent } from "../../../api/agents";
import { AgentAvatar } from "../AgentAvatar";
import { useI18n } from "../../../i18n";
import {
    knowledgeText,
    relativeTime,
    roleText,
    statusLabel,
    statusTone,
    type AgentRow,
} from "./agentsListModel";

const ESSENTIAL_WIDTHS = [320, 160, 130, 180, 146, 200];
const ADVANCED_WIDTHS = [280, 148, 140, 112, 136, 88, 232];

export type AgentsTableProps = {
    orgId: string;
    rows: AgentRow[];
    total: number;
    advanced: boolean;
    busyId: string | null;
    onCopyId: (agent: Agent) => void;
    onToggleStatus: (agent: Agent) => void;
    onDelete: (agent: Agent) => void;
    onClearFilters: () => void;
    canWrite?: boolean;
};

function agentPath(orgId: string, agentId: string, segment: string): string {
    return `/orgs/${encodeURIComponent(orgId)}/agents/${encodeURIComponent(agentId)}/${segment}`;
}

export function AgentsTable({
    orgId,
    rows,
    total,
    advanced,
    busyId,
    onCopyId,
    onToggleStatus,
    onDelete,
    onClearFilters,
    canWrite = true,
}: AgentsTableProps) {
    const { translate } = useI18n();
    const navigate = useNavigate();
    const widths = advanced ? ADVANCED_WIDTHS : ESSENTIAL_WIDTHS;

    const open = (agent: Agent) => navigate(agentPath(orgId, agent.id, "instructions"));
    const test = (agent: Agent) => navigate(agentPath(orgId, agent.id, "test-chat"));
    const configure = (agent: Agent) => navigate(agentPath(orgId, agent.id, "avancado"));

    return (
        <div className="poph-al-table">
            <table className="poph-al-grid" aria-label={translate("assistantsScreen.tableLabel")}>
                <colgroup>
                    {widths.map((width) => (
                        <col key={width} style={{ width }} />
                    ))}
                </colgroup>
                <thead>
                    <tr className="poph-al-grid__head">
                        <th scope="col" className="poph-al-grid__th">
                            {translate("assistantsScreen.columnAgent")}
                        </th>
                        {advanced && (
                            <th scope="col" className="poph-al-grid__th">
                                {translate("assistantsScreen.columnSlug")}
                            </th>
                        )}
                        <th scope="col" className="poph-al-grid__th">
                            {translate("assistantsScreen.columnChannel")}
                        </th>
                        <th scope="col" className="poph-al-grid__th">
                            {translate("assistantsScreen.columnStatus")}
                        </th>
                        {advanced && (
                            <th scope="col" className="poph-al-grid__th">
                                {translate("assistantsScreen.columnDepartment")}
                            </th>
                        )}
                        {!advanced && (
                            <th scope="col" className="poph-al-grid__th">
                                {translate("assistantsScreen.columnKnowledge")}
                            </th>
                        )}
                        {advanced && (
                            <th scope="col" className="poph-al-grid__th">
                                {translate("assistantsScreen.columnVersion")}
                            </th>
                        )}
                        {!advanced && (
                            <th scope="col" className="poph-al-grid__th">
                                {translate("assistantsScreen.columnUpdated")}
                            </th>
                        )}
                        <th scope="col" className="poph-al-grid__th poph-al-grid__th--actions">
                            {translate("assistantsScreen.columnActions")}
                        </th>
                    </tr>
                </thead>
                <tbody>
                    {rows.length === 0 && (
                        <tr>
                            <td className="poph-al-grid__empty" colSpan={widths.length}>
                                <SofaEmptyState
                                    title={translate("assistantsScreen.filterEmptyTitle")}
                                    description={translate("assistantsScreen.filterEmptyDescription")}
                                    action={
                                        <SofaButton variant="secondary" onClick={onClearFilters}>
                                            {translate("assistantsScreen.clearFilters")}
                                        </SofaButton>
                                    }
                                />
                            </td>
                        </tr>
                    )}
                    {rows.map((row) => {
                        const agent = row.agent;
                        const busy = busyId !== null;
                        return (
                            <tr
                                key={agent.id}
                                className="poph-al-grid__row"
                                onClick={() => open(agent)}
                            >
                                <td className="poph-al-grid__td poph-al-grid__td--agent">
                                    <Link
                                        className="poph-al-agent"
                                        to={agentPath(orgId, agent.id, "instructions")}
                                        onClick={(event) => event.stopPropagation()}
                                    >
                                        <AgentAvatar
                                            className="poph-al-avatar"
                                            name={agent.name.trim().split(/\s+/)[0] ?? agent.name}
                                            size={36}
                                            orgId={orgId}
                                            agentId={agent.id}
                                            avatarVersion={agent.avatar_version}
                                            borderColor={agent.avatar_border_color}
                                        />
                                        <span className="poph-al-agent__texts">
                                            <span className="poph-al-agent__name" title={agent.name}>
                                                {agent.name}
                                            </span>
                                            <span className="poph-al-agent__role" title={roleText(agent)}>
                                                {roleText(agent)}
                                            </span>
                                        </span>
                                    </Link>
                                </td>
                                {advanced && (
                                    <td className="poph-al-grid__td poph-al-grid__td--slug">
                                        <span className="poph-al-mono" title={agent.slug}>
                                            {agent.slug === "" ? translate("assistantsScreen.emptyValue") : agent.slug}
                                        </span>
                                    </td>
                                )}
                                <td className="poph-al-grid__td">
                                    {row.channelLabel === null ? (
                                        <span className="poph-al-quiet">
                                            {translate("assistantsScreen.noChannel")}
                                        </span>
                                    ) : (
                                        <SofaTypeChip>{row.channelLabel}</SofaTypeChip>
                                    )}
                                </td>
                                <td className="poph-al-grid__td">
                                    <SofaStatusIndicator
                                        tone={statusTone(agent.status)}
                                        className="poph-al-status"
                                    >
                                        {statusLabel(agent.status)}
                                    </SofaStatusIndicator>
                                </td>
                                {advanced && (
                                    <td className="poph-al-grid__td">
                                        <span className="poph-al-text">{row.department}</span>
                                    </td>
                                )}
                                {!advanced && (
                                    <td className="poph-al-grid__td">
                                        <span className="poph-al-text">{knowledgeText(row)}</span>
                                    </td>
                                )}
                                {advanced && (
                                    <td className="poph-al-grid__td">
                                        <span className="poph-al-mono poph-al-mono--muted">
                                            {translate("assistantsScreen.versionValue", {
                                                version: agent.version,
                                            })}
                                        </span>
                                    </td>
                                )}
                                {!advanced && (
                                    <td className="poph-al-grid__td">
                                        <span className="poph-al-text">
                                            {relativeTime(agent.updated_at)}
                                        </span>
                                    </td>
                                )}
                                <td
                                    className="poph-al-grid__td poph-al-grid__td--actions"
                                    onClick={(event) => event.stopPropagation()}
                                >
                                    <div className="poph-al-actions">
                                        <SofaButton
                                            variant="subtle"
                                            size="sm"
                                            className="poph-al-action"
                                            onClick={() => open(agent)}
                                        >
                                            {translate("assistantsScreen.open")}
                                        </SofaButton>
                                        <SofaButton
                                            variant="secondary"
                                            size="sm"
                                            className="poph-al-action"
                                            onClick={() => test(agent)}
                                        >
                                            {translate("assistantsScreen.test")}
                                        </SofaButton>
                                        <SofaMenu
                                            align="end"
                                            label={translate("assistantsScreen.rowActions", {
                                                name: agent.name,
                                            })}
                                            items={[
                                                {
                                                    id: "test",
                                                    label: translate("assistantsScreen.menuTest"),
                                                    icon: <IconPlay size={14} />,
                                                    onSelect: () => test(agent),
                                                },
                                                {
                                                    id: "advanced",
                                                    label: translate("assistantsScreen.menuAdvanced"),
                                                    icon: <IconSliders size={14} />,
                                                    onSelect: () => configure(agent),
                                                },
                                                {
                                                    id: "copy",
                                                    label: translate("assistantsScreen.menuCopyId"),
                                                    icon: <IconCopy size={14} />,
                                                    onSelect: () => onCopyId(agent),
                                                },
                                                ...(canWrite
                                                    ? [
                                                          {
                                                              id: "status",
                                                              label: translate(
                                                                  agent.status === "active"
                                                                      ? "assistantsScreen.menuPause"
                                                                      : "assistantsScreen.menuActivate",
                                                              ),
                                                              icon:
                                                                  agent.status === "active" ? (
                                                                      <IconPause size={14} />
                                                                  ) : (
                                                                      <IconPlay size={14} />
                                                                  ),
                                                              disabled: busy,
                                                              onSelect: () => onToggleStatus(agent),
                                                          },
                                                          {
                                                              id: "delete",
                                                              label: translate("assistantsScreen.menuDelete"),
                                                              icon: <IconTrash size={14} />,
                                                              danger: true,
                                                              disabled: busy,
                                                              onSelect: () => onDelete(agent),
                                                          },
                                                      ]
                                                    : []),
                                            ]}
                                            trigger={
                                                <SofaIconButton
                                                    className="poph-al-more"
                                                    label={translate("assistantsScreen.rowActions", {
                                                        name: agent.name,
                                                    })}
                                                    size={32}
                                                >
                                                    <IconMoreHorizontal size={15} aria-hidden="true" />
                                                </SofaIconButton>
                                            }
                                        />
                                    </div>
                                </td>
                            </tr>
                        );
                    })}
                </tbody>
            </table>
            <div className="poph-al-table__footer">
                <span>
                    {translate("assistantsScreen.footerShowing", {
                        shown: rows.length,
                        total,
                    })}
                </span>
                <span>{translate("assistantsScreen.footerHint")}</span>
            </div>
        </div>
    );
}

export function AgentsTableSkeleton({ advanced }: { advanced: boolean }) {
    const { translate } = useI18n();
    const columns = advanced ? 7 : 6;

    return (
        <div className="poph-al-table poph-al-table--loading" aria-busy="true">
            <p className="poph-al-sr" role="status">
                {translate("assistantsScreen.loading")}
            </p>
            <div className="poph-al-skeleton__head">
                <SofaSkeleton width={42} height={10} />
            </div>
            {[0, 1, 2].map((line) => (
                <div className="poph-al-skeleton__row" key={line}>
                    <div className="poph-al-skeleton__agent">
                        <SofaSkeleton width={36} height={36} radius="9px" />
                        <div className="poph-al-skeleton__texts">
                            <SofaSkeleton width={120} height={13} />
                            <SofaSkeleton width={160} height={12} />
                        </div>
                    </div>
                    {Array.from({ length: columns - 2 }, (_, index) => (
                        <SofaSkeleton key={index} width={72} height={12} />
                    ))}
                </div>
            ))}
        </div>
    );
}
