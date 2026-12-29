import type { ComponentType } from "react";
import {
    IconAlertCircle,
    IconAlertTriangle,
    IconArrowLeft,
    IconArrowRight,
    IconBarChart,
    IconBell,
    IconBot,
    IconBuilding,
    IconCalendar,
    IconCheck,
    IconCheckCircle,
    IconChevronDown,
    IconChevronLeft,
    IconChevronRight,
    IconChevronUp,
    IconClock,
    IconClose,
    IconCopy,
    IconDatabase,
    IconDownload,
    IconExternalLink,
    IconEye,
    IconEyeOff,
    IconFile,
    IconFilter,
    IconFolder,
    IconGear,
    IconGrid,
    IconInfo,
    IconKey,
    IconLink,
    IconList,
    IconLock,
    IconLogOut,
    IconMail,
    IconMapPin,
    IconMessage,
    IconMinus,
    IconMoreHorizontal,
    IconPause,
    IconPencil,
    IconPhone,
    IconPlay,
    IconPlus,
    IconRefresh,
    IconSearch,
    IconSend,
    IconShield,
    IconSliders,
    IconSortAsc,
    IconSortDesc,
    IconStar,
    IconTag,
    IconTrash,
    IconUpload,
    IconUser,
    IconUsers,
    IconWorkflow,
    IconXCircle,
    type SofaIconProps,
} from "@sofacoding/sofa-ui";
import { MascotIcon } from "../../mascot/MascotIcon";
import { departmentInitial, departmentTone } from "../departments/DepartmentAvatar";
import type { TranslationKey } from "../../i18n/catalog";
import type { UiConfig, UiModuleConfig } from "../../ui/config";
import {
    IconAddressBook,
    IconBookOpen,
    IconChat,
    IconGlobe,
    IconHome,
    IconLayoutGrid,
    IconMessagesSquare,
} from "./icons";

export type ShellNavId =
    | "home"
    | "inbox"
    | "internal"
    | "assistant"
    | "assistants"
    | "knowledge"
    | "channels"
    | "contacts"
    | "catalog"
    | "departments"
    | "users"
    | "company"
    | "help"
    | "diagnostics"
    | "flows"
    | `department:${string}`
    | `module:${string}`;

export type ShellNavCounter = "inbox" | "internal" | "agents" | "knowledge" | "channels";

export type ShellNavSection = 1 | 2 | 3 | 4 | 5;

export type DepartmentSignals = {
    open: number;
    unread: number;
    waiting: number;
    activity: boolean;
};

export type ShellNavItem = {
    id: ShellNavId;
    labelKey?: TranslationKey;
    label?: string;
    icon: ComponentType<SofaIconProps>;
    route: (orgId: string) => string;
    section: ShellNavSection;
    counter?: ShellNavCounter;
    exact?: boolean;
    hidden?: boolean;
    requiresAdmin?: boolean;
    requiresPopAuth?: boolean;
    toggle?: "assistant";
    seal?: string;
    departmentId?: string;
    departmentSignals?: DepartmentSignals;
    inviteId?: string;
    tone?: number;
};

export type ShellNavDepartment = {
    id: string;
    name: string;
    open: number;
    unread?: number;
    waiting?: number;
    activity?: boolean;
    inviteId?: string;
};

export const DEPARTMENT_NAV_LIMIT = 3;

export function departmentNavItems(
    departments: readonly ShellNavDepartment[],
): ShellNavItem[] {
    return departments
        .slice(0, DEPARTMENT_NAV_LIMIT)
        .map((department) => ({
            id: `department:${department.id}`,
            label: department.name,
            icon: IconUsers,
            route: (orgId) =>
                `${shellRoute("inbox", orgId)}?department=${encodeURIComponent(department.id)}`,
            section: 2,
            departmentId: department.id,
            departmentSignals: {
                open: department.open,
                unread: department.unread ?? 0,
                waiting: department.waiting ?? 0,
                activity: department.activity === true,
            },
            inviteId: department.inviteId,
            seal: departmentInitial(department.name),
            tone: departmentTone(department.id),
        }));
}

export type ShellRouteId = Exclude<ShellNavId, `department:${string}` | `module:${string}`>;

export function allowedShellNav(
    items: readonly ShellNavItem[],
    admin: boolean,
    popAuth = false,
): ShellNavItem[] {
    return items.filter(
        (item) =>
            (item.requiresAdmin !== true || admin) &&
            (item.requiresPopAuth !== true || popAuth),
    );
}

export function visibleShellNav(items: readonly ShellNavItem[]): ShellNavItem[] {
    return items.filter((item) => item.hidden !== true);
}

export function shellRoute(id: ShellRouteId, orgId: string): string {
    const base = `/orgs/${encodeURIComponent(orgId)}`;
    switch (id) {
        case "home":
            return `${base}/inicio`;
        case "inbox":
            return `${base}/inbox`;
        case "internal":
            return `${base}/inbox/internal`;
        case "assistant":
            return `${base}/inicio`;
        case "assistants":
            return `${base}/agents`;
        case "knowledge":
            return `${base}/knowledge`;
        case "channels":
            return `${base}/channels`;
        case "contacts":
            return `${base}/contacts`;
        case "catalog":
            return `${base}/products`;
        case "departments":
            return `${base}/departamentos`;
        case "users":
            return `${base}/usuarios`;
        case "company":
            return `${base}/empresa`;
        case "help":
            return `${base}/ajuda`;
        case "diagnostics":
            return `${base}/diagnostico`;
        case "flows":
            return `${base}/flows`;
    }
}

export const SHELL_NAV: readonly ShellNavItem[] = [
    {
        id: "home",
        labelKey: "shell.navHome",
        seal: "inicio",
        icon: IconHome,
        route: (orgId) => shellRoute("home", orgId),
        section: 1,
        exact: true,
    },
    {
        id: "inbox",
        labelKey: "shell.navInbox",
        seal: "conversas",
        icon: IconChat,
        route: (orgId) => shellRoute("inbox", orgId),
        section: 1,
        counter: "inbox",
    },
    {
        id: "internal",
        labelKey: "shell.navInternal",
        seal: "internas",
        icon: IconMessagesSquare,
        route: (orgId) => shellRoute("internal", orgId),
        section: 1,
        counter: "internal",
    },
    {
        id: "assistants",
        labelKey: "shell.navAssistants",
        seal: "agentes",
        icon: IconUsers,
        route: (orgId) => shellRoute("assistants", orgId),
        section: 1,
        counter: "agents",
    },
    {
        id: "knowledge",
        labelKey: "shell.navKnowledge",
        seal: "conhecimento",
        icon: IconBookOpen,
        route: (orgId) => shellRoute("knowledge", orgId),
        section: 1,
    },
    {
        id: "channels",
        labelKey: "shell.navChannels",
        seal: "canais",
        icon: IconGlobe,
        route: (orgId) => shellRoute("channels", orgId),
        section: 1,
        counter: "channels",
    },
    {
        id: "contacts",
        labelKey: "contacts.title",
        seal: "contatos",
        icon: IconAddressBook,
        route: (orgId) => shellRoute("contacts", orgId),
        section: 1,
    },
    {
        id: "catalog",
        labelKey: "shell.navCatalog",
        seal: "catalogo",
        icon: IconLayoutGrid,
        route: (orgId) => shellRoute("catalog", orgId),
        section: 3,
    },
    {
        id: "departments",
        labelKey: "shell.navDepartments",
        icon: IconUsers,
        route: (orgId) => shellRoute("departments", orgId),
        section: 3,
        hidden: true,
    },
    {
        id: "users",
        labelKey: "shell.navTeam",
        seal: "membros",
        icon: IconUsers,
        route: (orgId) => shellRoute("users", orgId),
        section: 3,
        requiresAdmin: true,
        requiresPopAuth: true,
    },
    {
        id: "company",
        labelKey: "shell.navCompany",
        seal: "empresa",
        icon: IconBuilding,
        route: (orgId) => shellRoute("company", orgId),
        section: 3,
    },
    {
        id: "assistant",
        labelKey: "shell.navAssistant",
        icon: MascotIcon,
        route: (orgId) => shellRoute("assistant", orgId),
        section: 4,
        toggle: "assistant",
    },
];

export const SHELL_NAV_ADVANCED: readonly ShellNavItem[] = [
    {
        id: "diagnostics",
        labelKey: "shell.navDiagnostics",
        seal: "diagnostico",
        icon: IconBarChart,
        route: (orgId) => shellRoute("diagnostics", orgId),
        section: 5,
        requiresAdmin: true,
    },
];

export const POP_FLOW_NAV_ITEM: ShellNavItem = {
    id: "flows",
    labelKey: "navigation.popFlow",
    icon: IconWorkflow,
    route: (orgId) => shellRoute("flows", orgId),
    section: 1,
};

export function popFlowNavItem(
    config: Pick<UiConfig, "pop_flow_label" | "pop_flow_section">,
    locale: string,
): ShellNavItem {
    const section: ShellNavSection =
        config.pop_flow_section === "management" ? 3 : 1;
    const label =
        config.pop_flow_label?.[locale] ?? config.pop_flow_label?.["en-US"];
    if (label === undefined) return { ...POP_FLOW_NAV_ITEM, section };
    return {
        id: POP_FLOW_NAV_ITEM.id,
        label,
        icon: POP_FLOW_NAV_ITEM.icon,
        route: POP_FLOW_NAV_ITEM.route,
        section,
    };
}

const MODULE_ICONS: Readonly<Record<string, ComponentType<SofaIconProps>>> = {
    "alert-circle": IconAlertCircle,
    "alert-triangle": IconAlertTriangle,
    "arrow-left": IconArrowLeft,
    "arrow-right": IconArrowRight,
    "bar-chart": IconBarChart,
    bell: IconBell,
    bot: IconBot,
    building: IconBuilding,
    calendar: IconCalendar,
    check: IconCheck,
    "check-circle": IconCheckCircle,
    "chevron-down": IconChevronDown,
    "chevron-left": IconChevronLeft,
    "chevron-right": IconChevronRight,
    "chevron-up": IconChevronUp,
    clock: IconClock,
    close: IconClose,
    copy: IconCopy,
    database: IconDatabase,
    download: IconDownload,
    "external-link": IconExternalLink,
    eye: IconEye,
    "eye-off": IconEyeOff,
    file: IconFile,
    filter: IconFilter,
    folder: IconFolder,
    gear: IconGear,
    grid: IconGrid,
    info: IconInfo,
    key: IconKey,
    link: IconLink,
    list: IconList,
    lock: IconLock,
    "log-out": IconLogOut,
    mail: IconMail,
    "map-pin": IconMapPin,
    message: IconMessage,
    minus: IconMinus,
    "more-horizontal": IconMoreHorizontal,
    pause: IconPause,
    pencil: IconPencil,
    phone: IconPhone,
    play: IconPlay,
    plus: IconPlus,
    refresh: IconRefresh,
    search: IconSearch,
    send: IconSend,
    shield: IconShield,
    sliders: IconSliders,
    "sort-asc": IconSortAsc,
    "sort-desc": IconSortDesc,
    star: IconStar,
    tag: IconTag,
    trash: IconTrash,
    upload: IconUpload,
    user: IconUser,
    users: IconUsers,
    workflow: IconWorkflow,
    "x-circle": IconXCircle,
};

export function moduleNavItems(
    modules: readonly UiModuleConfig[],
    discoveries: Readonly<Record<string, { readonly status: string }>>,
    locale: string,
): ShellNavItem[] {
    const items: ShellNavItem[] = [];
    for (const module of modules) {
        if (discoveries[module.id]?.status !== "ready") continue;
        const label = module.label[locale] ?? module.label["en-US"] ?? module.id;
        items.push({
            id: `module:${module.id}`,
            label,
            icon: MODULE_ICONS[module.icon] ?? IconGrid,
            route: (orgId) => `/orgs/${encodeURIComponent(orgId)}/${module.route}`,
            section: module.section === "management" ? 3 : 1,
        });
    }
    return items;
}

export function isShellNavActive(
    item: ShellNavItem,
    pathname: string,
    orgId: string,
    search = "",
): boolean {
    const [target, targetQuery = ""] = item.route(orgId).split("?");
    if (item.departmentId !== undefined) {
        const wanted = new URLSearchParams(targetQuery).get("department");
        const current = new URLSearchParams(search).get("department");
        return pathname === target && wanted === current;
    }
    if (item.id === "inbox" && new URLSearchParams(search).has("department")) {
        return false;
    }
    if (item.id === "inbox") {
        const internal = shellRoute("internal", orgId);
        if (pathname === internal || pathname.startsWith(`${internal}/`)) return false;
    }
    const legacySegments =
        item.id === "departments"
            ? ["structure", "equipe"]
            : item.id === "diagnostics"
              ? ["operacao"]
              : [];
    if (item.exact) {
        return pathname === target || pathname === `/orgs/${encodeURIComponent(orgId)}`;
    }
    const legacy = legacySegments.some((segment) => {
        const path = `/orgs/${encodeURIComponent(orgId)}/${segment}`;
        return pathname === path || pathname.startsWith(`${path}/`);
    });
    if (legacy) return true;
    return pathname === target || pathname.startsWith(`${target}/`);
}
