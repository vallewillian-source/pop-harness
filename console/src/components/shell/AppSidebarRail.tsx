import {
    Fragment,
    useCallback,
    useEffect,
    useRef,
    useState,
    type ComponentType,
    type ReactElement,
    type ReactNode,
} from "react";
import { Link, useLocation, useNavigate } from "react-router-dom";
import {
    IconBuilding,
    IconCheck,
    IconPlus,
    IconSearch,
    SofaCountChip,
    SofaIcon,
    SofaIconButton,
    SofaMenu,
    SofaSidebarRail,
    SofaTooltip,
    type SofaIconProps,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";
import { useSession } from "../../session/Session";
import { OrgSwitchError, type OrgSwitchErrorKind } from "../../session/organization";
import { useGuardChanges } from "../GuardChanges";
import { brandSeal } from "../../ui/brand";
import { useUiConfig } from "../../ui/UiConfigProvider";
import { usePopFlow } from "../../extensions/popFlow";
import { useModules } from "../../extensions/modules/ModuleProvider";
import { useFocusModeOptional } from "./focusMode";
import { MascotIcon } from "../../mascot/MascotIcon";
import { DepartmentAvatar } from "../departments/DepartmentAvatar";
import { GlobalSearch } from "./GlobalSearch";
import { IconBotOutline, IconChevronsUpDown } from "./icons";
import { SidebarAccount } from "./SidebarAccount";
import { NotificationPrompt } from "../notifications/NotificationPrompt";
import { useConsoleMode } from "./mode";
import type { HomeCounts } from "./homeData";
import {
    allowedShellNav,
    departmentNavItems,
    isShellNavActive,
    moduleNavItems,
    popFlowNavItem,
    SHELL_NAV,
    SHELL_NAV_ADVANCED,
    shellRoute,
    visibleShellNav,
    type ShellNavDepartment,
    type ShellNavItem,
} from "./nav";
import "../../styles/app-rail.css";

const RAIL_KEY = "poph-console.rail";
const TOOLTIP_DELAY_MS = 400;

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

function IconPanelRight(props: SofaIconProps) {
    return (
        <SofaIcon {...props}>
            <rect x="3" y="4" width="18" height="16" rx="2" />
            <path d="M15 4v16" />
            <path d="m9 9 3 3-3 3" />
        </SofaIcon>
    );
}

function IconChevronRight(props: SofaIconProps) {
    return (
        <SofaIcon {...props}>
            <path d="m9 6 6 6-6 6" />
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

function BrandSeal({ logoUrl }: { logoUrl: string }) {
    return (
        <span className="poph-navrail__brand" aria-hidden="true">
            <img className="poph-navrail__brand-image" src={brandSeal(logoUrl)} alt="" />
        </span>
    );
}

function useRailTooltip() {
    const [open, setOpen] = useState(false);
    const timer = useRef<number | undefined>(undefined);

    useEffect(() => () => window.clearTimeout(timer.current), []);

    const schedule = useCallback((next: boolean) => {
        window.clearTimeout(timer.current);
        if (!next) {
            setOpen(false);
            return;
        }
        timer.current = window.setTimeout(() => setOpen(true), TOOLTIP_DELAY_MS);
    }, []);

    return {
        open,
        onOpenChange: schedule,
        onFocus: () => schedule(true),
        onBlur: () => schedule(false),
    };
}

type RailTipProps = {
    label: string;
    caption: string | undefined;
    open: boolean;
    onOpenChange: (open: boolean) => void;
    children: ReactElement;
};

function RailTip({ label, caption, open, onOpenChange, children }: RailTipProps) {
    return (
        <SofaTooltip
            placement="right"
            label={label}
            caption={caption}
            open={open}
            onOpenChange={onOpenChange}
            isTriggerInteractive={false}
        >
            {children}
        </SofaTooltip>
    );
}

function RailItem({
    item,
    orgId,
    pathname,
    search,
    counts,
    unreadCount,
    internalUnreadCount,
    collapsed,
    onOpenInvite,
}: {
    item: ShellNavItem;
    orgId: string;
    pathname: string;
    search: string;
    counts: HomeCounts;
    unreadCount: number;
    internalUnreadCount: number;
    collapsed: boolean;
    onOpenInvite?: (inviteId: string) => void;
}) {
    const { translate } = useI18n();
    const tip = useRailTooltip();
    const label =
        item.label ?? (item.labelKey === undefined ? "" : translate(item.labelKey));
    const active = isShellNavActive(item, pathname, orgId, search);
    const department = item.departmentId !== undefined;
    const signals = item.departmentSignals;
    const invite = item.inviteId;
    const count = department
        ? Math.max(signals?.waiting ?? 0, signals?.unread ?? 0)
        : item.counter === undefined
          ? 0
          : item.counter === "inbox"
            ? unreadCount
            : item.counter === "internal"
              ? internalUnreadCount
              : counts[item.counter];
    const attention =
        (item.counter === "inbox" || item.counter === "internal") && count > 0;
    const LineIcon =
        (item.labelKey === undefined ? undefined : RAIL_ICONS[item.labelKey]) ?? item.icon;

    const seal = department ? (
        <DepartmentAvatar
            id={item.departmentId ?? ""}
            name={label}
            className="poph-navrail__seal--department"
        />
    ) : (
        <span className="poph-navrail__seal" aria-hidden="true">
            <LineIcon size={13} />
        </span>
    );

    let aside: ReactNode;
    if (department) {
        if (invite !== undefined) {
            aside = collapsed ? (
                <span className="poph-navrail__invite-mark" aria-hidden="true">
                    !
                </span>
            ) : (
                <span className="poph-navrail__invite">
                    {translate("navigation.departmentInviteTag")}
                </span>
            );
        } else if (signals !== undefined && signals.waiting > 0) {
            aside = (
                <SofaCountChip className="poph-navrail__count poph-navrail__count--attention">
                    {signals.waiting}
                </SofaCountChip>
            );
        } else if (signals !== undefined && signals.unread > 0) {
            aside = (
                <SofaCountChip className="poph-navrail__count">
                    {signals.unread}
                </SofaCountChip>
            );
        } else if (signals?.activity === true) {
            aside = <span className="poph-navrail__activity" aria-hidden="true" />;
        } else {
            aside = null;
        }
    } else {
        aside =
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
    }

    const row =
        invite !== undefined ? (
            <button
                type="button"
                className="poph-navrail__item poph-navrail__item--invite"
                aria-label={label}
                onFocus={collapsed ? tip.onFocus : undefined}
                onBlur={collapsed ? tip.onBlur : undefined}
                onClick={() => onOpenInvite?.(invite)}
            >
                {seal}
                <span className="poph-navrail__text">{label}</span>
                {aside !== null && <span className="poph-navrail__aside">{aside}</span>}
            </button>
        ) : (
            <Link
                to={item.route(orgId)}
                className={
                    active
                        ? "poph-navrail__item poph-navrail__item--active"
                        : "poph-navrail__item"
                }
                aria-current={active ? "page" : undefined}
                onFocus={collapsed ? tip.onFocus : undefined}
                onBlur={collapsed ? tip.onBlur : undefined}
            >
                {seal}
                <span className="poph-navrail__text">{label}</span>
                {aside !== null && <span className="poph-navrail__aside">{aside}</span>}
            </Link>
        );

    if (!collapsed) return row;

    const waiting = signals?.waiting ?? 0;
    const caption =
        department && waiting > 0
            ? translate("navigation.waitingCount", { count: waiting })
            : count > 0
              ? translate("navigation.unreadCount", { count })
              : undefined;

    return (
        <RailTip
            label={label}
            caption={caption}
            open={tip.open}
            onOpenChange={tip.onOpenChange}
        >
            <span className="poph-navrail__tip">{row}</span>
        </RailTip>
    );
}

function RailLink({
    label,
    url,
    collapsed,
}: {
    label: string;
    url: string;
    collapsed: boolean;
}) {
    const tip = useRailTooltip();
    const row = (
        <a
            className="poph-navrail__item poph-navrail__link"
            href={url}
            target="_blank"
            rel="noopener noreferrer"
            onFocus={collapsed ? tip.onFocus : undefined}
            onBlur={collapsed ? tip.onBlur : undefined}
        >
            <span className="poph-navrail__seal" aria-hidden="true">
                <IconExternal size={13} />
            </span>
            <span className="poph-navrail__text">{label}</span>
        </a>
    );

    if (!collapsed) return row;

    return (
        <RailTip
            label={label}
            caption={undefined}
            open={tip.open}
            onOpenChange={tip.onOpenChange}
        >
            <span className="poph-navrail__tip">{row}</span>
        </RailTip>
    );
}

function ViewAllLink({
    orgId,
    pathname,
    collapsed,
}: {
    orgId: string;
    pathname: string;
    collapsed: boolean;
}) {
    const { translate } = useI18n();
    const label = translate("shell.viewAllDepartments");
    const target = shellRoute("departments", orgId);
    const active = pathname === target || pathname.startsWith(`${target}/`);
    return (
        <Link
            to={target}
            className={
                active
                    ? "poph-navrail__viewall poph-navrail__viewall--active"
                    : "poph-navrail__viewall"
            }
            aria-label={label}
            aria-current={active ? "page" : undefined}
        >
            {collapsed ? (
                <IconChevronRight size={12} aria-hidden="true" />
            ) : (
                <span className="poph-navrail__viewall-text">{label}</span>
            )}
        </Link>
    );
}

export type AppSidebarRailProps = {
    orgId: string;
    counts: HomeCounts;
    unreadCount?: number;
    internalUnreadCount?: number;
    departments?: readonly ShellNavDepartment[];
    onOpenShortcuts: () => void;
    assistantOpen?: boolean;
    onToggleAssistant?: () => void;
    onOpenInvite?: (inviteId: string) => void;
    onCreateDepartment?: () => void;
    search?: ReactNode;
    onOrgSwitchError: (kind: OrgSwitchErrorKind) => void;
};

export function AppSidebarRail({
    orgId,
    counts,
    unreadCount = 0,
    internalUnreadCount = 0,
    departments = [],
    onOpenShortcuts,
    assistantOpen = false,
    onToggleAssistant,
    onOpenInvite,
    onCreateDepartment,
    search,
    onOrgSwitchError,
}: AppSidebarRailProps) {
    const { translate, locale } = useI18n();
    const { advanced } = useConsoleMode();
    const {
        session,
        canAdmin,
        memberships: sessionMemberships,
        switching: sessionSwitching,
        switchOrganization,
    } = useSession();
    const memberships = sessionMemberships ?? [];
    const switching = sessionSwitching ?? false;
    const guard = useGuardChanges();
    const { pathname, search: locationSearch } = useLocation();
    const navigate = useNavigate();
    const ui = useUiConfig();
    const popFlow = usePopFlow();
    const modules = useModules();
    const focusMode = useFocusModeOptional();
    const [rail, setRail] = useState<RailState>(initialRailState);
    const focused = focusMode?.active === true;
    const focusedRef = useRef(focused);
    focusedRef.current = focused;
    const collapsed = focused || rail === "collapsed";
    const operatorView =
        session?.kind === "human" &&
        (session.role === "operator" || session.role === "service");
    const navigation = visibleShellNav(
        allowedShellNav(
            advanced ? [...SHELL_NAV, ...SHELL_NAV_ADVANCED] : SHELL_NAV,
            canAdmin,
            ui.pop_auth && session?.kind === "human",
        ),
    )
        .filter((item) => !operatorView || item.section !== 3)
        .concat(popFlow.available ? [popFlowNavItem(ui, locale)] : [])
        .concat(moduleNavItems(ui.modules, modules.discoveries, locale));
    const assistant = navigation.find((item) => item.toggle === "assistant");
    const assistantLabel =
        assistant?.label ??
        (assistant?.labelKey === undefined
            ? translate("shell.navAssistant")
            : translate(assistant.labelKey));
    const departmentItems = departmentNavItems(departments);
    const items = [...navigation, ...departmentItems]
        .filter((item) => item.toggle !== "assistant")
        .sort((left, right) => left.section - right.section);
    const org = session?.orgs.find((item) => item.id === orgId);
    const orgName = org?.name ?? "";
    const canSwitchOrg = (session?.orgs.length ?? 0) > 1 || session?.scope === "global";
    const sortedMemberships = [...memberships].sort((left, right) =>
        left.name.localeCompare(right.name),
    );
    const currentMembership = sortedMemberships.find((item) => item.current);
    const humanSelector = session?.kind === "human" && sortedMemberships.length > 0;
    const displayOrgName = humanSelector
        ? (currentMembership?.name ?? sortedMemberships[0]?.name ?? orgName)
        : orgName;
    const humanMenu = humanSelector && sortedMemberships.length > 1;

    async function activateOrganization(tenantId: string) {
        try {
            await switchOrganization(tenantId);
        } catch (error) {
            onOrgSwitchError(
                error instanceof OrgSwitchError ? error.kind : "switch-failed",
            );
        }
    }

    function requestOrganizationSwitch(tenantId: string) {
        if (switching) return;
        const membership = sortedMemberships.find((item) => item.tenantId === tenantId);
        if (membership === undefined || membership.current) return;
        guard.tryRun(() => activateOrganization(tenantId));
    }

    useEffect(() => {
        const onPress = (event: KeyboardEvent) => {
            if (focusedRef.current) return;
            if (!(event.ctrlKey || event.metaKey) || !event.shiftKey || event.altKey) return;
            if (event.key.toLowerCase() !== "d") return;
            event.preventDefault();
            setRail((current) => {
                const next: RailState = current === "expanded" ? "collapsed" : "expanded";
                persistRailState(next);
                return next;
            });
        };
        window.addEventListener("keydown", onPress);
        return () => window.removeEventListener("keydown", onPress);
    }, []);

    function toggleRail() {
        if (focused) return;
        setRail((current) => {
            const next: RailState = current === "expanded" ? "collapsed" : "expanded";
            persistRailState(next);
            return next;
        });
    }

    const humanOrgItems = sortedMemberships.map((membership) => ({
        id: membership.tenantId,
        label: membership.current
            ? `${membership.name} (${translate("navigation.organizationCurrent")})`
            : membership.name,
        icon: membership.current ? (
            <IconCheck size={14} aria-hidden="true" />
        ) : (
            <IconBuilding size={14} />
        ),
        disabled: membership.current,
        onSelect: () => requestOrganizationSwitch(membership.tenantId),
    }));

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

    const showUpdown = humanMenu || (!humanSelector && orgItems.length > 1);

    const identity = (
        <>
            <BrandSeal logoUrl={ui.logo_url} />
            <span className="poph-navrail__company-text">
                <span className="poph-navrail__company-name">{displayOrgName}</span>
                <span className="poph-navrail__company-product">{ui.product_name}</span>
            </span>
            {showUpdown && (
                <span className="poph-navrail__updown" aria-hidden="true">
                    <IconChevronsUpDown size={14} />
                </span>
            )}
        </>
    );

    const searchField = search ?? (
        <GlobalSearch orgs={session?.orgs ?? []} orgId={orgId} variant="panel" />
    );

    const head = collapsed ? (
        <div className="poph-navrail__head">
            {humanMenu ? (
                <SofaMenu
                    label={translate("navigation.organizationMenu")}
                    align="start"
                    items={humanOrgItems}
                    trigger={
                        <button
                            type="button"
                            className="poph-navrail__brand poph-navrail__brand--button"
                            aria-label={translate("navigation.organizationSwitcher", {
                                name: displayOrgName,
                            })}
                            disabled={switching}
                        >
                            <img
                                className="poph-navrail__brand-image"
                                src={brandSeal(ui.logo_url)}
                                alt=""
                            />
                        </button>
                    }
                />
            ) : (
                <BrandSeal logoUrl={ui.logo_url} />
            )}
            <button
                type="button"
                className="poph-navrail__expand"
                aria-label={translate("navigation.expandPanel")}
                aria-expanded={false}
                disabled={focused}
                onClick={toggleRail}
            >
                <IconPanelLeft size={16} />
            </button>
            {focused ? (
                <button
                    type="button"
                    className="poph-navrail__search-button"
                    aria-label={translate("shell.searchLabel")}
                    disabled={focused}
                >
                    <IconSearch size={16} />
                </button>
            ) : (
                <div className="poph-navrail__search">{searchField}</div>
            )}
            <div className="poph-navrail__head-divider" aria-hidden="true" />
        </div>
    ) : (
        <div className="poph-navrail__head">
            {humanMenu ? (
                <SofaMenu
                    label={translate("navigation.organizationMenu")}
                    align="start"
                    className="poph-navrail__org-menu"
                    items={humanOrgItems}
                    trigger={
                        <button
                            type="button"
                            className="poph-navrail__company"
                            aria-label={translate("navigation.organizationSwitcher", {
                                name: displayOrgName,
                            })}
                            disabled={switching}
                        >
                            {identity}
                        </button>
                    }
                />
            ) : humanSelector ? (
                <div className="poph-navrail__company poph-navrail__company--static">
                    {identity}
                </div>
            ) : canSwitchOrg && orgItems.length > 0 ? (
                <SofaMenu
                    label={translate("navigation.organizationMenu")}
                    align="start"
                    className="poph-navrail__org-menu"
                    items={orgItems}
                    trigger={
                        <button
                            type="button"
                            className="poph-navrail__company"
                            aria-label={translate("navigation.organizationSwitcher", {
                                name: orgName,
                            })}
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
            <div className="poph-navrail__search">{searchField}</div>
        </div>
    );

    return (
        <SofaSidebarRail
            className={`poph-navrail${collapsed ? " poph-navrail--collapsed" : ""}`}
            label={translate("navigation.railLabel")}
            header={head}
            footer={
                <div className="poph-navrail__foot">
                    <button
                        type="button"
                        className={
                            assistantOpen
                                ? "poph-navrail__bot poph-navrail__bot--open"
                                : "poph-navrail__bot"
                        }
                        aria-label={assistantLabel}
                        aria-pressed={assistantOpen}
                        onClick={onToggleAssistant}
                    >
                        <span className="poph-navrail__mascot" aria-hidden="true">
                            <MascotIcon size={22} />
                        </span>
                        <span className="poph-navrail__bot-label">{assistantLabel}</span>
                        <span className="poph-navrail__bot-aside" aria-hidden="true">
                            <IconPanelRight size={16} />
                        </span>
                    </button>
                    <div className="poph-navrail__foot-divider" aria-hidden="true" />
                    <div className="poph-navrail__account-area">
                        <NotificationPrompt orgId={orgId} variant="card" />
                        <SidebarAccount
                            orgId={orgId}
                            orgName={displayOrgName}
                            onOpenShortcuts={onOpenShortcuts}
                            collapsed={collapsed}
                        />
                    </div>
                </div>
            }
        >
            {items.map((item, index) => {
                const previous = items[index - 1];
                const next = items[index + 1];
                const divider = previous !== undefined && previous.section !== item.section;
                const departmentsEnd =
                    item.section === 2 && (next === undefined || next.section !== 2);
                const headingVariant: "departments" | "management" | "advanced" | null =
                    !divider
                        ? null
                        : item.section === 2
                          ? "departments"
                          : item.section === 3
                            ? "management"
                            : item.section === 5
                              ? "advanced"
                              : null;
                const syntheticDepartments =
                    canAdmin &&
                    onCreateDepartment !== undefined &&
                    departmentItems.length === 0 &&
                    divider &&
                    item.section === 3;

                const headingNode = (variant: "departments" | "management" | "advanced") => (
                    <div
                        className={`poph-navrail__section poph-navrail__section--${variant}`}
                    >
                        <span className="poph-navrail__section-text">
                            {variant === "departments"
                                ? translate("navigation.departmentsGroup")
                                : variant === "management"
                                  ? translate("navigation.managementGroup")
                                  : translate("shell.advancedGroup")}
                        </span>
                        {variant === "departments" && canAdmin && onCreateDepartment !== undefined && (
                            <button
                                type="button"
                                className="poph-navrail__section-create"
                                aria-label={translate("navigation.newDepartment")}
                                title={translate("navigation.newDepartment")}
                                onClick={onCreateDepartment}
                            >
                                <IconPlus size={15} aria-hidden="true" />
                            </button>
                        )}
                    </div>
                );

                return (
                    <Fragment key={item.id}>
                        {divider && <div className="poph-navrail__divider" aria-hidden="true" />}
                        {syntheticDepartments && (
                            <>
                                {headingNode("departments")}
                                <ViewAllLink
                                    orgId={orgId}
                                    pathname={pathname}
                                    collapsed={collapsed}
                                />
                                <div className="poph-navrail__divider" aria-hidden="true" />
                            </>
                        )}
                        {headingVariant !== null && headingNode(headingVariant)}
                        <RailItem
                            item={item}
                            orgId={orgId}
                            pathname={pathname}
                            search={locationSearch}
                            counts={counts}
                            unreadCount={unreadCount}
                            internalUnreadCount={internalUnreadCount}
                            collapsed={collapsed}
                            onOpenInvite={onOpenInvite}
                        />
                        {departmentsEnd && (
                            <ViewAllLink
                                orgId={orgId}
                                pathname={pathname}
                                collapsed={collapsed}
                            />
                        )}
                    </Fragment>
                );
            })}
            {ui.links.length > 0 && (
                <>
                    <div className="poph-navrail__divider" aria-hidden="true" />
                    {ui.links.map((link, index) => (
                        <RailLink
                            key={`${link.label}-${index}`}
                            label={link.label}
                            url={link.url}
                            collapsed={collapsed}
                        />
                    ))}
                </>
            )}
        </SofaSidebarRail>
    );
}
