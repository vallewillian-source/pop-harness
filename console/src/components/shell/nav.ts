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
    IconCircleHelp,
    IconHome,
    IconLayoutGrid,
} from "./icons";

export type ShellNavId =
    | "inicio"
    | "assistentes"
    | "conhecimento"
    | "canais"
    | "catalogo"
    | "equipe"
    | "empresa"
    | "ajuda"
    | "diagnostico";

export type ShellNavCounter = "agents" | "knowledge" | "channels";

export type ShellNavItem = {
    id: ShellNavId;
    labelKey: TranslationKey;
    icon: ComponentType<SofaIconProps>;
    route: (orgId: string) => string;
    section: 1 | 2 | 3 | 4;
    counter?: ShellNavCounter;
    exact?: boolean;
};

export function shellRoute(id: ShellNavId, orgId: string): string {
    const base = `/orgs/${encodeURIComponent(orgId)}`;
    switch (id) {
        case "inicio":
            return `${base}/inicio`;
        case "assistentes":
            return `${base}/agents`;
        case "conhecimento":
            return `${base}/knowledge`;
        case "canais":
            return `${base}/channels`;
        case "catalogo":
            return `${base}/products`;
        case "equipe":
            return `${base}/structure`;
        case "empresa":
            return `${base}/empresa`;
        case "ajuda":
            return `${base}/ajuda`;
        case "diagnostico":
            return `${base}/operacao`;
    }
}

export const SHELL_NAV: readonly ShellNavItem[] = [
    {
        id: "inicio",
        labelKey: "shell.navHome",
        icon: IconHome,
        route: (orgId) => shellRoute("inicio", orgId),
        section: 1,
        exact: true,
    },
    {
        id: "assistentes",
        labelKey: "shell.navAssistants",
        icon: IconUsers,
        route: (orgId) => shellRoute("assistentes", orgId),
        section: 1,
        counter: "agents",
    },
    {
        id: "conhecimento",
        labelKey: "shell.navKnowledge",
        icon: IconBookOpen,
        route: (orgId) => shellRoute("conhecimento", orgId),
        section: 1,
        counter: "knowledge",
    },
    {
        id: "canais",
        labelKey: "shell.navChannels",
        icon: IconMessage,
        route: (orgId) => shellRoute("canais", orgId),
        section: 1,
        counter: "channels",
    },
    {
        id: "catalogo",
        labelKey: "shell.navCatalog",
        icon: IconLayoutGrid,
        route: (orgId) => shellRoute("catalogo", orgId),
        section: 2,
    },
    {
        id: "equipe",
        labelKey: "shell.navTeam",
        icon: IconUsers,
        route: (orgId) => shellRoute("equipe", orgId),
        section: 2,
    },
    {
        id: "empresa",
        labelKey: "shell.navCompany",
        icon: IconBuilding,
        route: (orgId) => shellRoute("empresa", orgId),
        section: 3,
    },
    {
        id: "ajuda",
        labelKey: "shell.navHelp",
        icon: IconCircleHelp,
        route: (orgId) => shellRoute("ajuda", orgId),
        section: 3,
    },
];

export const SHELL_NAV_ADVANCED: readonly ShellNavItem[] = [
    {
        id: "diagnostico",
        labelKey: "shell.navDiagnostics",
        icon: IconBarChart,
        route: (orgId) => shellRoute("diagnostico", orgId),
        section: 4,
    },
];

export function isShellNavActive(item: ShellNavItem, pathname: string, orgId: string): boolean {
    const target = item.route(orgId);
    if (item.exact) {
        return pathname === target || pathname === `/orgs/${encodeURIComponent(orgId)}`;
    }
    return pathname === target || pathname.startsWith(`${target}/`);
}
