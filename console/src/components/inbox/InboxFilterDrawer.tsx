import {
    SofaButton,
    SofaDrawer,
    SofaFilterSelect,
    SofaFilterToggle,
    type SofaFilterSelectOption,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import type { InboxFilters, InboxStatus } from "./inboxData";

export type InboxFilterDrawerProps = {
    open: boolean;
    onClose: () => void;
    filters: InboxFilters;
    channelOptions: SofaFilterSelectOption[];
    departmentOptions: SofaFilterSelectOption[];
    statusOptions: SofaFilterSelectOption[];
    onChange: (change: Partial<InboxFilters>) => void;
    onClear: () => void;
};

export function InboxFilterDrawer({
    open,
    onClose,
    filters,
    channelOptions,
    departmentOptions,
    statusOptions,
    onChange,
    onClear,
}: InboxFilterDrawerProps) {
    const { translate: t } = useI18n();

    return (
        <SofaDrawer
            open={open}
            onOpenChange={(next) => {
                if (!next) onClose();
            }}
            title={t("inbox.filtersTitle")}
            closeLabel={t("inbox.closeFilters")}
            className="poph-inbox-filterdrawer"
            size="sm"
            footer={
                <>
                    <SofaButton variant="subtle" size="sm" onClick={onClear}>
                        {t("inbox.clearFilters")}
                    </SofaButton>
                    <SofaButton variant="primary" size="sm" onClick={onClose}>
                        {t("inbox.applyFilters")}
                    </SofaButton>
                </>
            }
        >
            <div className="poph-inbox-filterdrawer__fields">
                <SofaFilterSelect
                    label={t("inbox.filterChannel")}
                    value={filters.channel}
                    onChange={(channel) => onChange({ channel })}
                    options={channelOptions}
                />
                <SofaFilterSelect
                    label={t("inbox.filterDepartment")}
                    value={filters.department}
                    onChange={(department) => onChange({ department })}
                    options={departmentOptions}
                />
                <SofaFilterSelect
                    label={t("inbox.filterStatus")}
                    value={filters.status}
                    onChange={(status) => onChange({ status: status as InboxStatus })}
                    options={statusOptions}
                />
                <SofaFilterToggle
                    label={t("inbox.filterUnread")}
                    pressed={filters.unread}
                    onChange={(unread) => onChange({ unread })}
                />
            </div>
        </SofaDrawer>
    );
}
