import { SofaFilterSelect, SofaSearchField } from "@sofacoding/sofa-ui";
import { useAffordance } from "../../assistant";
import { useI18n } from "../../i18n";
import type { TeamFilters, TeamStatusFilter } from "./teamData";

export type TeamToolbarProps = {
    filters: TeamFilters;
    advanced: boolean;
    summary: string;
    onChange: (change: Partial<TeamFilters>) => void;
};

export function TeamToolbar({ filters, advanced, summary, onChange }: TeamToolbarProps) {
    const { translate: t } = useI18n();

    const statusOptions: { value: TeamStatusFilter; label: string }[] = [
        {
            value: "all",
            label: advanced ? t("team.statusAllArchived") : t("team.statusAll"),
        },
        { value: "active", label: t("team.statusActivePlural") },
        { value: "inactive", label: t("team.statusInactivePlural") },
        ...(advanced
            ? [
                  {
                      value: "archived" as TeamStatusFilter,
                      label: t("team.statusArchivedPlural"),
                  },
              ]
            : []),
    ];

    useAffordance({
        id: "team.search",
        kind: "text",
        label: t("team.searchLabel"),
        value: filters.search,
        onChange: (value) => onChange({ search: String(value) }),
    });

    useAffordance({
        id: "team.status",
        kind: "select",
        label: t("team.statusFilter"),
        value: filters.status,
        options: statusOptions.map((option) => option.value),
        onChange: (value) => onChange({ status: String(value) as TeamStatusFilter }),
    });

    return (
        <div className="poph-team-toolbar">
            <div className="poph-team-toolbar__left">
                <SofaSearchField
                    label={t("team.searchLabel")}
                    value={filters.search}
                    onValueChange={(search) => onChange({ search })}
                    placeholder={t("team.searchPlaceholder")}
                    clearLabel={t("team.clearSearch")}
                    size="md"
                    className="poph-team-toolbar__search"
                />
                <SofaFilterSelect
                    label={t("team.statusFilter")}
                    value={filters.status}
                    onChange={(status) => onChange({ status: status as TeamStatusFilter })}
                    options={statusOptions}
                />
            </div>
            <div className="poph-team-toolbar__right">
                <span className="poph-team-toolbar__summary">{summary}</span>
            </div>
        </div>
    );
}
