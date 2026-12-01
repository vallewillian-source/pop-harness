import {
    SofaFilterSelect,
    SofaFilterToggle,
    SofaSearchField,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";
import type {
    AgentChannelFilter,
    AgentStatusFilter,
    AgentsFilter,
} from "./agentsListModel";

export type AgentsToolbarProps = {
    filter: AgentsFilter;
    shown: number;
    total: number;
    onChange: (filter: AgentsFilter) => void;
};

export function AgentsToolbar({ filter, shown, total, onChange }: AgentsToolbarProps) {
    const { translate } = useI18n();

    return (
        <div className="poph-al-toolbar">
            <div className="poph-al-toolbar__filters">
                <SofaSearchField
                    className="poph-al-search"
                    label={translate("assistantsScreen.searchLabel")}
                    placeholder={translate("assistantsScreen.searchPlaceholder")}
                    clearLabel={translate("assistantsScreen.clearSearch")}
                    size="md"
                    value={filter.search}
                    onValueChange={(search) => onChange({ ...filter, search })}
                />
                <SofaFilterSelect
                    label={translate("assistantsScreen.filterStatus")}
                    value={filter.status}
                    onChange={(status) =>
                        onChange({ ...filter, status: status as AgentStatusFilter })
                    }
                    options={[
                        { value: "all", label: translate("assistantsScreen.filterStatusAll") },
                        { value: "active", label: translate("assistantsScreen.filterStatusActive") },
                        {
                            value: "inactive",
                            label: translate("assistantsScreen.filterStatusInactive"),
                        },
                        {
                            value: "archived",
                            label: translate("assistantsScreen.filterStatusArchived"),
                        },
                    ]}
                />
                <SofaFilterSelect
                    label={translate("assistantsScreen.filterChannel")}
                    value={filter.channel}
                    onChange={(channel) =>
                        onChange({ ...filter, channel: channel as AgentChannelFilter })
                    }
                    options={[
                        { value: "all", label: translate("assistantsScreen.filterChannelAll") },
                        {
                            value: "whatsapp",
                            label: translate("assistantsScreen.filterChannelWhatsapp"),
                        },
                        { value: "site", label: translate("assistantsScreen.filterChannelSite") },
                        {
                            value: "element",
                            label: translate("assistantsScreen.filterChannelElement"),
                        },
                    ]}
                />
                <SofaFilterToggle
                    label={translate("assistantsScreen.filterActiveOnly")}
                    pressed={filter.activeOnly}
                    onChange={(activeOnly) => onChange({ ...filter, activeOnly })}
                />
            </div>
            <p className="poph-al-toolbar__count">
                {translate("assistantsScreen.filterCount", { shown, total })}
            </p>
        </div>
    );
}
