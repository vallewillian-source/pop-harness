import {
    Fragment,
    useEffect,
    useRef,
    useState,
    type ComponentType,
    type ReactNode,
} from "react";
import { Link, useLocation, useNavigate } from "react-router-dom";
import {
    IconBuilding,
    SofaCountChip,
    SofaIcon,
    SofaIconButton,
    SofaMenu,
    SofaSidebarRail,
    SofaStatusIndicator,
    type SofaIconProps,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";
import { useSession } from "../../session/Session";
import { useHealth } from "../health";
import { useUiConfig } from "../../ui/UiConfigProvider";
import { homeReadiness, useHomeData } from "./homeData";
import { GlobalSearch } from "./GlobalSearch";
import { IconBotOutline } from "./icons";
import { ModeChip } from "./ModeChip";
import { SidebarAccount } from "./SidebarAccount";
import { useConsoleMode } from "./mode";
import type { HomeCounts } from "./homeData";
import {
    allowedShellNav,
    departmentNavItems,
    isShellNavActive,
    SHELL_NAV,
    SHELL_NAV_ADVANCED,
    type ShellNavDepartment,
    type ShellNavItem,
} from "./nav";
import "../../styles/app-rail.css";

const RAIL_KEY = "poph-console.rail";

type RailState = "expanded" | "collapsed";

const RAIL_ICONS: Partial<Record<TranslationKey, ComponentType<SofaIconProps>>> = {
    "shell.navAssistants": IconBotOutline,
};

function initialRailState(): RailState {
    if (typeof window === "undefined") return "expanded";
    try {
        const stored = window.localStorage.getItem(RAIL_KEY);
        if (stored === "expanded" || stored === "collapsed") return stored;
    } catch {
        return "expanded";
    }
    if (typeof window.matchMedia === "function") {
        return window.matchMedia("(min-width: 1441px)").matches ? "expanded" : "collapsed";
    }
    return "expanded";
}

function persistRailState(state: RailState) {
    try {
        window.localStorage.setItem(RAIL_KEY, state);
    } catch {
        return;
    }
}

function IconPanelLeft(props: SofaIconProps) {
    return (
        <SofaIcon {...props}>
            <rect x="3" y="4" width="18" height="16" rx="2" />
            <path d="M9 4v16" />
            <path d="m15 9-3 3 3 3" />
        </SofaIcon>
    );
}

function IconExternal(props: SofaIconProps) {
    return (
        <SofaIcon {...props}>
            <path d="M14 4h6v6" />
            <path d="M20 4 10 14" />
            <path d="M18 13v5a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h5" />
        </SofaIcon>
    );
}

function BrandSeal({ logoUrl, name }: { logoUrl: string; name: string }) {
    if (logoUrl !== "") {
        return (
            <span className="poph-navrail__brand" aria-hidden="true">
                <img className="poph-navrail__brand-image" src={logoUrl} alt="" />
            </span>
        );
    }
    return (
        <span className="poph-navrail__brand" aria-hidden="true">
            <svg
                className="poph-navrail__brand-glyph"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.8"
                strokeLinecap="round"
                strokeLinejoin="round"
                focusable="false"
                aria-label={name}
            >
                <path d="M4 6a3 3 0 0 1 3-3h10a3 3 0 0 1 3 3v7a3 3 0 0 1-3 3h-5l-5 4v-4a3 3 0 0 1-3-3z" />
                <path d="M8 8.5h8" />
                <path d="M8 11.5h5" />
            </svg>
        </span>
    );
}

function RailItem({
    item,
    orgId,
    pathname,
    search,
    counts,
    unreadCount,
    departmentCounts,
    assistantOpen,
    onToggleAssistant,
    collapsed,
}: {
    item: ShellNavItem;
    orgId: string;
    pathname: string;
    search: string;
    counts: HomeCounts;
    unreadCount: number;
    departmentCounts: Record<string, number>;
    assistantOpen: boolean;
    onToggleAssistant?: () => void;
    collapsed: boolean;
}) {
    const { translate } = useI18n();
    const label =
        item.label ?? (item.labelKey === undefined ? "" : translate(item.labelKey));
    const active = isShellNavActive(item, pathname, orgId, search);
    const count =
        item.departmentId !== undefined
            ? (departmentCounts[item.departmentId] ?? 0)
            : item.counter === undefined
              ? 0
              : item.counter === "inbox"
                ? unreadCount
                : counts[item.counter];
    const attention = item.counter === "inbox" && count > 0;
    const title = count > 0 ? `${label} · ${count}` : label;
    const LineIcon = (item.labelKey === undefined ? undefined : RAIL_ICONS[item.labelKey]) ?? item.icon;
    const isAssistant = item.toggle === "assistant";
    const seal = item.seal;
    const sealSource =
        seal === undefined
            ? null
            : `/menu/${seal}${active ? "-ativo" : ""}.png`;

    const sealNode =
        item.departmentId !== undefined ? (
            <span
                className={`poph-navrail__seal poph-navrail__seal--department poph-navrail__seal--tone-${item.tone ?? 0}`}
                aria-hidden="true"
            >
                {item.seal ?? ""}
            </span>
        ) : sealSource !== null ? (
            <span className="poph-navrail__seal" aria-hidden="true">
                <img className="poph-navrail__seal-image" src={sealSource} alt="" />
            </span>
        ) : (
            <span
                className={
                    isAssistant && assistantOpen
                        ? "poph-navrail__seal poph-navrail__seal--assistant"
                        : "poph-navrail__seal poph-navrail__seal--line"
                }
                aria-hidden="true"
            >
                <LineIcon size={16} />
            </span>
        );

    const counter =
        count > 0 ? (
            <SofaCountChip
                className={
                    attention
                        ? "poph-navrail__count poph-navrail__count--attention"
                        : "poph-navrail__count"
                }
            >
                {count}
            </SofaCountChip>
        ) : null;

    if (isAssistant) {
        return (
            <button
                type="button"
                className={
                    assistantOpen
                        ? "poph-navrail__item poph-navrail__item--toggle poph-navrail__item--assistant-open"
                        : "poph-navrail__item poph-navrail__item--toggle"
                }
                aria-pressed={assistantOpen}
                title={title}
                onClick={onToggleAssistant}
            >
                {sealNode}
                <span className="poph-navrail__text">{label}</span>
            </button>
        );
    }

    return (
        <Link
            to={item.route(orgId)}
            className={
                active
                    ? "poph-navrail__item poph-navrail__item--active"
                    : "poph-navrail__item"
            }
            aria-current={active ? "page" : undefined}
            title={collapsed ? title : undefined}
        >
            {sealNode}
            <span className="poph-navrail__text">{label}</span>
            {counter}
        </Link>
    );
}

export type AppSidebarRailProps = {
    orgId: string;
    counts: HomeCounts;
    unreadCount?: number;
    departments?: readonly ShellNavDepartment[];
    onOpenShortcuts: () => void;
    assistantOpen?: boolean;
    onToggleAssistant?: () => void;
    search?: ReactNode;
};

export function AppSidebarRail({
    orgId,
    counts,
    unreadCount = 0,
    departments = [],
    onOpenShortcuts,
    assistantOpen = false,
    onToggleAssistant,
    search,
}: AppSidebarRailProps) {
    const { translate } = useI18n();
    const { health, disconnected, degraded } = useHealth();
    const { advanced } = useConsoleMode();
    const { session, canAdmin } = useSession();
    const { pathname, search: locationSearch } = useLocation();
    const navigate = useNavigate();
    const ui = useUiConfig();
    const { data } = useHomeData(orgId);
    const [rail, setRail] = useState<RailState>(initialRailState);
    const [focusSearch, setFocusSearch] = useState(false);
    const searchHost = useRef<HTMLDivElement>(null);
    const collapsed = rail === "collapsed";
    const healthy = health?.status === "ok" && !disconnected && !degraded;
    const readiness = homeReadiness(data);
    const configured =
        data === null ? healthy : readiness.activeAgents > 0 && readiness.channelConnected;
    const statusLabel = disconnected
        ? translate("shell.statusOffline")
        : healthy && configured
          ? translate("shell.statusOk")
          : translate("shell.statusNotConfigured");
    const statusTone = disconnected ? "danger" : healthy && configured ? "success" : "attention";
    const navigation = allowedShellNav(
        advanced ? [...SHELL_NAV, ...SHELL_NAV_ADVANCED] : SHELL_NAV,
        canAdmin,
    );
    const departmentItems = departmentNavItems(departments);
    const departmentCounts: Record<string, number> = {};
    for (const department of departments) {
        departmentCounts[department.id] = department.open;
    }
    const items = [...navigation, ...departmentItems].sort(
        (left, right) => left.section - right.section,
    );
    const org = session?.orgs.find((item) => item.id === orgId);
    const orgName = org?.name ?? "";
    const canSwitchOrg = (session?.orgs.length ?? 0) > 1 || session?.scope === "global";

    useEffect(() => {
        if (!focusSearch || collapsed) return;
        const input = searchHost.current?.querySelector("input");
        input?.focus();
        setFocusSearch(false);
    }, [focusSearch, collapsed]);

    function toggleRail() {
        setRail((current) => {
            const next: RailState = current === "expanded" ? "collapsed" : "expanded";
            persistRailState(next);
            return next;
        });
    }

    function openSearch() {
        if (collapsed) {
            persistRailState("expanded");
            setRail("expanded");
        }
        setFocusSearch(true);
    }

    const identity = (
        <>
            <BrandSeal logoUrl={ui.logo_url} name={ui.product_name} />
            <span className="poph-navrail__company-text">
                <span className="poph-navrail__company-name">{orgName}</span>
                <span className="poph-navrail__company-product">{ui.product_name}</span>
            </span>
        </>
    );

    const orgItems = (session?.orgs ?? []).map((entry) => ({
        id: entry.id,
        label: entry.name,
        icon: <IconBuilding size={14} />,
        onSelect: () => navigate(`/orgs/${encodeURIComponent(entry.id)}/inicio`),
    }));

    if (session?.scope === "global") {
        orgItems.push({
            id: "all",
            label: translate("shell.globalCompanies"),
            icon: <IconBuilding size={14} />,
            onSelect: () => navigate("/orgs"),
        });
    }

    return (
        <SofaSidebarRail
            className={`poph-navrail${collapsed ? " poph-navrail--collapsed" : ""}`}
            label={translate("navigation.railLabel")}
            header={
                <div className="poph-navrail__head">
                    {collapsed ? (
                        <button
                            type="button"
                            className="poph-navrail__brand-button"
                            aria-label={translate("navigation.expandPanel")}
                            aria-expanded={false}
                            title={translate("navigation.expandPanel")}
                            onClick={toggleRail}
                        >
                            <BrandSeal logoUrl={ui.logo_url} name={ui.product_name} />
                        </button>
                    ) : (
                        <>
                            {canSwitchOrg && orgItems.length > 0 ? (
                                <SofaMenu
                                    label={translate("navigation.organizationMenu")}
                                    align="start"
                                    items={orgItems}
                                    trigger={
                                        <button
                                            type="button"
                                            className="poph-navrail__company"
                                            aria-label={translate(
                                                "navigation.organizationSwitcher",
                                                { name: orgName },
                                            )}
                                        >
                                            {identity}
                                        </button>
                                    }
                                />
                            ) : (
                                <div className="poph-navrail__company poph-navrail__company--static">
                                    {identity}
                                </div>
                            )}
                            <SofaIconButton
                                size={28}
                                className="poph-navrail__collapse"
                                label={translate("navigation.collapsePanel")}
                                aria-expanded
                                onClick={toggleRail}
                            >
                                <IconPanelLeft size={16} />
                            </SofaIconButton>
                        </>
                    )}
                    {collapsed ? (
                        <button
                            type="button"
                            className="poph-navrail__search-button"
                            aria-label={translate("shell.searchLabel")}
                            title={translate("shell.searchLabel")}
                            onClick={openSearch}
                        >
                            <SofaIcon size={17}>
                                <circle cx="11" cy="11" r="7" />
                                <path d="m20 20-3.5-3.5" />
                            </SofaIcon>
                        </button>
                    ) : (
                        <div className="poph-navrail__search" ref={searchHost}>
                            {search ?? (
                                <GlobalSearch
                                    orgs={session?.orgs ?? []}
                                    orgId={orgId}
                                    variant="panel"
                                />
                            )}
                        </div>
                    )}
                </div>
            }
            footer={
                <div className="poph-navrail__foot">
                    <div className="poph-navrail__foot-row">
                        {collapsed ? (
                            <span className="poph-navrail__status-dot" title={statusLabel}>
                                <span
                                    className={`poph-navrail__status-dot-mark poph-navrail__status-dot-mark--${statusTone}`}
                                    aria-hidden="true"
                                />
                                <span className="poph-navrail__sr">{statusLabel}</span>
                            </span>
                        ) : (
                            <SofaStatusIndicator
                                tone={statusTone}
                                className={
                                    healthy && configured
                                        ? "poph-navrail__status poph-navrail__status--ok"
                                        : "poph-navrail__status"
                                }
                            >
                                {statusLabel}
                            </SofaStatusIndicator>
                        )}
                        {!collapsed && <ModeChip />}
                    </div>
                    <div className="poph-navrail__foot-divider" aria-hidden="true" />
                    <SidebarAccount
                        orgId={orgId}
                        orgName={orgName}
                        onOpenShortcuts={onOpenShortcuts}
                        collapsed={collapsed}
                    />
                </div>
            }
        >
            {items.map((item, index) => {
                const previous = items[index - 1];
                const divider = previous !== undefined && previous.section !== item.section;
                const heading =
                    divider && item.section === 2
                        ? translate("navigation.departmentsGroup")
                        : divider && item.section === 3
                          ? translate("navigation.managementGroup")
                          : divider && item.section === 5
                            ? translate("shell.advancedGroup")
                            : null;

                return (
                    <Fragment key={item.id}>
                        {divider && <div className="poph-navrail__divider" aria-hidden="true" />}
                        {heading !== null && (
                            <span className="poph-navrail__section">{heading}</span>
                        )}
                        <RailItem
                            item={item}
                            orgId={orgId}
                            pathname={pathname}
                            search={locationSearch}
                            counts={counts}
                            unreadCount={unreadCount}
                            departmentCounts={departmentCounts}
                            assistantOpen={assistantOpen}
                            onToggleAssistant={onToggleAssistant}
                            collapsed={collapsed}
                        />
                    </Fragment>
                );
            })}
            {ui.links.length > 0 && (
                <>
                    <div className="poph-navrail__divider" aria-hidden="true" />
                    {ui.links.map((link, index) => (
                        <a
                            key={`${link.label}-${index}`}
                            className="poph-navrail__item poph-navrail__link"
                            href={link.url}
                            target="_blank"
                            rel="noopener noreferrer"
                            aria-label={link.label}
                            title={collapsed ? link.label : undefined}
                        >
                            {collapsed ? (
                                <span
                                    className="poph-navrail__seal poph-navrail__seal--line"
                                    aria-hidden="true"
                                >
                                    <IconExternal size={16} />
                                </span>
                            ) : (
                                <span className="poph-navrail__text">{link.label}</span>
                            )}
                        </a>
                    ))}
                </>
            )}
        </SofaSidebarRail>
    );
}
