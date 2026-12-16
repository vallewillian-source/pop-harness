import { useEffect, useRef, type ReactNode } from "react";
import {
    IconClose,
    IconSliders,
    SofaButton,
    SofaIconButton,
    SofaSearchField,
    SofaStatusIndicator,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { DepartmentAvatar } from "../departments/DepartmentAvatar";

export type InboxListTab<Id extends string> = {
    id: Id;
    label: string;
    short: string;
    count: number;
    attention?: boolean;
};

export type InboxActiveFilter = {
    id: string;
    label: string;
    remove: () => void;
};

export type InboxListHeaderProps<Id extends string> = {
    title: string;
    seal?: string;
    sealId?: string;
    back?: { label: string; onClick: () => void };
    live: boolean;
    action?: ReactNode;
    search: string;
    onSearch: (value: string) => void;
    searchLabel: string;
    searchPlaceholder: string;
    clearLabel: string;
    mobile: boolean;
    filterOpen: boolean;
    onFilterOpenChange: (open: boolean) => void;
    filtersActive: boolean;
    filterPanel: ReactNode;
    activeFilters: InboxActiveFilter[];
    onClearFilters: () => void;
    tabsLabel: string;
    tabs: InboxListTab<Id>[];
    tab: Id;
    onTab: (id: Id) => void;
};

export function InboxListHeader<Id extends string>({
    title,
    seal,
    sealId,
    back,
    live,
    action,
    search,
    onSearch,
    searchLabel,
    searchPlaceholder,
    clearLabel,
    mobile,
    filterOpen,
    onFilterOpenChange,
    filtersActive,
    filterPanel,
    activeFilters,
    onClearFilters,
    tabsLabel,
    tabs,
    tab,
    onTab,
}: InboxListHeaderProps<Id>) {
    const { translate: t } = useI18n();
    const filterRef = useRef<HTMLDivElement | null>(null);

    useEffect(() => {
        if (!filterOpen || mobile) return;
        const onPointerDown = (event: MouseEvent) => {
            const target = event.target;
            if (!(target instanceof Node)) return;
            if (filterRef.current !== null && filterRef.current.contains(target)) return;
            onFilterOpenChange(false);
        };
        const onKeyDown = (event: KeyboardEvent) => {
            if (event.key === "Escape") onFilterOpenChange(false);
        };
        document.addEventListener("mousedown", onPointerDown);
        document.addEventListener("keydown", onKeyDown);
        return () => {
            document.removeEventListener("mousedown", onPointerDown);
            document.removeEventListener("keydown", onKeyDown);
        };
    }, [filterOpen, mobile, onFilterOpenChange]);

    useEffect(() => {
        if (!mobile) return;
        const active = document.querySelector<HTMLElement>(".poph-inbox-tab--active");
        active?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
    }, [tab, mobile]);

    return (
        <header className="poph-inbox-head">
            {back !== undefined && (
                <button type="button" className="poph-inbox-head__back" onClick={back.onClick}>
                    {"‹ "}
                    {back.label}
                </button>
            )}
            <div className="poph-inbox-head__top">
                <div className="poph-inbox-head__titleline">
                    {seal !== undefined && (
                        <DepartmentAvatar
                            id={sealId ?? ""}
                            name={seal}
                            className="poph-inbox-head__seal"
                        />
                    )}
                    <h1 className="poph-inbox-head__title">{title}</h1>
                    <span
                        className={
                            live
                                ? "poph-inbox-live"
                                : "poph-inbox-live poph-inbox-live--reconnecting"
                        }
                    >
                        <SofaStatusIndicator tone={live ? "success" : "attention"}>
                            {live ? t("inbox.live") : t("inbox.liveReconnecting")}
                        </SofaStatusIndicator>
                    </span>
                </div>
                {action !== undefined && <div className="poph-inbox-head__action">{action}</div>}
            </div>
            <div className="poph-inbox-searchline">
                <SofaSearchField
                    className="poph-inbox-searchline__field"
                    label={searchLabel}
                    value={search}
                    onValueChange={onSearch}
                    placeholder={searchPlaceholder}
                    clearLabel={clearLabel}
                    size="md"
                />
                <div className="poph-inbox-filter" ref={filterRef}>
                    {mobile ? (
                        <SofaButton
                            variant="subtle"
                            size="sm"
                            className={
                                filtersActive
                                    ? "poph-inbox-filter__label poph-inbox-filter__label--active"
                                    : "poph-inbox-filter__label"
                            }
                            icon={<IconSliders size={16} aria-hidden="true" />}
                            aria-expanded={filterOpen}
                            aria-haspopup="dialog"
                            onClick={() => onFilterOpenChange(!filterOpen)}
                        >
                            {t("inbox.filters")}
                        </SofaButton>
                    ) : (
                        <>
                            <SofaIconButton
                                className={
                                    filtersActive
                                        ? "poph-inbox-filter__button poph-inbox-filter__button--active"
                                        : "poph-inbox-filter__button"
                                }
                                label={t("inbox.filters")}
                                size={32}
                                aria-expanded={filterOpen}
                                aria-haspopup="dialog"
                                onClick={() => onFilterOpenChange(!filterOpen)}
                            >
                                <IconSliders size={16} />
                            </SofaIconButton>
                            {filterOpen && (
                                <div
                                    className="poph-inbox-filter__panel"
                                    role="dialog"
                                    aria-label={t("inbox.filters")}
                                >
                                    {filterPanel}
                                </div>
                            )}
                        </>
                    )}
                </div>
            </div>
            {activeFilters.length > 0 && (
                <div className="poph-inbox-filters">
                    {activeFilters.map((filter) => (
                        <span className="poph-inbox-filterchip" key={filter.id}>
                            <span className="poph-inbox-filterchip__label">{filter.label}</span>
                            <button
                                type="button"
                                className="poph-inbox-filterchip__remove"
                                aria-label={t("inbox.removeFilter", { label: filter.label })}
                                onClick={filter.remove}
                            >
                                <IconClose size={12} aria-hidden="true" />
                            </button>
                        </span>
                    ))}
                    <button
                        type="button"
                        className="poph-inbox-filters__clear"
                        onClick={onClearFilters}
                    >
                        {t("inbox.clearFilterShort")}
                    </button>
                </div>
            )}
            <div className="poph-inbox-tabs" role="tablist" aria-label={tabsLabel}>
                {tabs.map((item) => (
                    <button
                        key={item.id}
                        type="button"
                        role="tab"
                        aria-selected={tab === item.id}
                        className={
                            tab === item.id ? "poph-inbox-tab poph-inbox-tab--active" : "poph-inbox-tab"
                        }
                        onClick={() => onTab(item.id)}
                    >
                        <span className="poph-inbox-tab__long">{item.label}</span>
                        <span className="poph-inbox-tab__short">{item.short}</span>
                        <span
                            className={
                                item.attention === true && item.count > 0
                                    ? "poph-inbox-tab__count poph-inbox-tab__count--queue"
                                    : "poph-inbox-tab__count"
                            }
                        >
                            {item.count}
                        </span>
                    </button>
                ))}
            </div>
        </header>
    );
}
