import { useEffect } from "react";
import { useLocation } from "react-router-dom";
import type { TranslationKey } from "../i18n/catalog";
import { translate, useLocale } from "../i18n";
import { useUiConfig } from "./UiConfigProvider";

/** What a route contributes to the tab title: a page and, optionally, its section. */
export type TitleParts = { page: TranslationKey; section?: TranslationKey } | null;

const AGENT_TABS: Record<string, TranslationKey> = {
    instructions: "agentTabs.speech",
    "knowledge-base": "agentTabs.knowledge",
    atendimento: "agentTabs.service",
    files: "agentTabs.files",
    "test-chat": "agentTabs.test",
    avancado: "agentTabs.advanced",
};

const ORG_PAGES: Record<string, TranslationKey> = {
    inicio: "home.pageTitle",
    empresa: "shell.navCompany",
    knowledge: "shell.navKnowledge",
    ajuda: "shell.navHelp",
    departamentos: "shell.navDepartments",
    structure: "shell.navDepartments",
    equipe: "shell.navDepartments",
    usuarios: "shell.navTeam",
    products: "shell.navCatalog",
    operacao: "operation.pageTitle",
    diagnostico: "diagnostics.pageTitle",
    matrix: "element.pageTitle",
};

/** Maps a pathname to the translation keys of its title; `null` falls back to the generic one. */
export function titlePartsFor(pathname: string): TitleParts {
    const segments = pathname.split("/").filter(Boolean);
    const [first, orgId, area, ...rest] = segments;

    if (first === "login") return { page: "documentTitle.login" };
    if (first === "signup") return { page: "documentTitle.signup" };
    if (first === "password") {
        return {
            page: orgId === "reset" ? "documentTitle.passwordReset" : "documentTitle.passwordForgot",
        };
    }
    if (first === "inicio") return { page: "home.pageTitle" };
    if (first === "empresas" || (first === "orgs" && segments.length === 1)) {
        return { page: "companies.pageTitle" };
    }
    if (first !== "orgs" || orgId === undefined) return null;
    if (area === undefined) return { page: "home.pageTitle" };

    switch (area) {
        case "inbox":
            if (rest[0] === "internal") {
                return rest[1] === undefined
                    ? { page: "internal.pageTitle" }
                    : { page: "documentTitle.internalChat", section: "internal.pageTitle" };
            }
            return rest[0] === undefined
                ? { page: "inbox.pageTitle" }
                : { page: "documentTitle.conversation", section: "inbox.pageTitle" };
        case "channels":
            if (rest[0] === "whatsapp") {
                return { page: "documentTitle.connectWhatsapp", section: "shell.navChannels" };
            }
            if (rest[0] === "element") {
                return { page: "element.pageTitle", section: "shell.navChannels" };
            }
            return { page: "shell.navChannels" };
        case "agents": {
            if (rest[0] === undefined) return { page: "shell.navAssistants" };
            if (rest[0] === "new") {
                return { page: "documentTitle.newAssistant", section: "shell.navAssistants" };
            }
            const tab = rest[1] === undefined ? undefined : AGENT_TABS[rest[1]];
            return tab === undefined
                ? { page: "documentTitle.assistant", section: "shell.navAssistants" }
                : { page: tab, section: "shell.navAssistants" };
        }
        default: {
            const page = ORG_PAGES[area];
            return page === undefined ? null : { page };
        }
    }
}

/** Builds the tab title for a route in the current language. */
export function buildDocumentTitle(pathname: string, product: string): string {
    const parts = titlePartsFor(pathname);
    if (parts === null) return translate("documentTitle.fallback", { product });
    const page = translate(parts.page);
    if (parts.section === undefined) {
        return translate("documentTitle.withPage", { page, product });
    }
    return translate("documentTitle.withSection", {
        page,
        section: translate(parts.section),
        product,
    });
}

/** Keeps `document.title` on `<screen> · <instance name>` for the route and language in use. */
export function useDocumentTitle(): void {
    const { pathname } = useLocation();
    const { product_name: product } = useUiConfig();
    const locale = useLocale();
    useEffect(() => {
        document.title = buildDocumentTitle(pathname, product);
    }, [pathname, product, locale]);
}
