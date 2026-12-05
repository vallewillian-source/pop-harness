import type { ComponentType } from "react";
import {
    IconBarChart,
    IconBuilding,
    IconMessage,
    IconUsers,
    type SofaIconProps,
} from "@sofacoding/sofa-ui";
import type { TranslationKey } from "../../i18n/catalog";
import {
    IconBookOpen,
    IconBotOutline,
    IconCircleHelp,
    IconHome,
    IconInbox,
    IconLayoutGrid,
} from "./icons";

export type ShellNavId =
    | "home"
    | "inbox"
    | "assistant"
    | "assistants"
    | "knowledge"
    | "channels"
    | "catalog"
    | "team"
    | "company"
    | "help"
    | "diagnostics";

export type ShellNavCounter = "inbox" | "agents" | "knowledge" | "channels";

export type ShellNavItem = {
    id: ShellNavId;
    labelKey: TranslationKey;
    icon: ComponentType<SofaIconProps>;
    route: (orgId: string) => string;
    section: 1 | 2 | 3 | 4;
    counter?: ShellNavCounter;
    exact?: boolean;
    requiresAdmin?: boolean;
    toggle?: "assistant";
    seal?: string;
};

export function allowedShellNav(
    items: readonly ShellNavItem[],
    admin: boolean,
): ShellNavItem[] {
    return items.filter((item) => item.requiresAdmin !== true || admin);
}

export function shellRoute(id: ShellNavId, orgId: string): string {
    const base = `/orgs/${encodeURIComponent(orgId)}`;
    switch (id) {
        case "home":
            return `${base}/inicio`;
        case "inbox":
            return `${base}/inbox`;
        case "assistant":
            return `${base}/inicio`;
        case "assistants":
            return `${base}/agents`;
        case "knowledge":
            return `${base}/knowledge`;
        case "channels":
            return `${base}/channels`;
        case "catalog":
            return `${base}/products`;
        case "team":
            return `${base}/equipe`;
        case "company":
            return `${base}/empresa`;
        case "help":
            return `${base}/ajuda`;
        case "diagnostics":
            return `${base}/diagnostico`;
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
        icon: IconInbox,
        route: (orgId) => shellRoute("inbox", orgId),
        section: 1,
        counter: "inbox",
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
        icon: IconMessage,
        route: (orgId) => shellRoute("channels", orgId),
        section: 1,
        counter: "channels",
    },
    {
        id: "catalog",
        labelKey: "shell.navCatalog",
        seal: "catalogo",
        icon: IconLayoutGrid,
        route: (orgId) => shellRoute("catalog", orgId),
        section: 2,
    },
    {
        id: "team",
        labelKey: "shell.navTeam",
        seal: "membros",
        icon: IconUsers,
        route: (orgId) => shellRoute("team", orgId),
        section: 2,
    },
    {
        id: "company",
        labelKey: "shell.navCompany",
        seal: "empresa",
        icon: IconBuilding,
        route: (orgId) => shellRoute("company", orgId),
        section: 2,
    },
    {
        id: "help",
        labelKey: "shell.navHelp",
        seal: "ajuda",
        icon: IconCircleHelp,
        route: (orgId) => shellRoute("help", orgId),
        section: 2,
    },
    {
        id: "assistant",
        labelKey: "shell.navAssistant",
        icon: IconBotOutline,
        route: (orgId) => shellRoute("assistant", orgId),
        section: 3,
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
        section: 4,
        requiresAdmin: true,
    },
];

export function isShellNavActive(item: ShellNavItem, pathname: string, orgId: string): boolean {
    const target = item.route(orgId);
    const legacy =
        item.id === "team"
            ? `/orgs/${encodeURIComponent(orgId)}/structure`
            : item.id === "diagnostics"
              ? `/orgs/${encodeURIComponent(orgId)}/operacao`
              : null;
    if (item.exact) {
        return pathname === target || pathname === `/orgs/${encodeURIComponent(orgId)}`;
    }
    if (legacy !== null && (pathname === legacy || pathname.startsWith(`${legacy}/`))) {
        return true;
    }
    return pathname === target || pathname.startsWith(`${target}/`);
}
