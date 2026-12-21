import { catalogs as consoleCatalogs, flatCatalogs as consoleFlatCatalogs } from "@console/i18n/catalog";
import type { Locale } from "./index";
import { auth as enAuth } from "./en-US/auth";
import { shell as enShell } from "./en-US/shell";
import { inbox as enInbox } from "./en-US/inbox";
import { conversation as enConversation } from "./en-US/conversation";
import { details as enDetails } from "./en-US/details";
import { internal as enInternal } from "./en-US/internal";
import { bot as enBot } from "./en-US/bot";
import { auth as ptAuth } from "./pt-BR/auth";
import { shell as ptShell } from "./pt-BR/shell";
import { inbox as ptInbox } from "./pt-BR/inbox";
import { conversation as ptConversation } from "./pt-BR/conversation";
import { details as ptDetails } from "./pt-BR/details";
import { internal as ptInternal } from "./pt-BR/internal";
import { bot as ptBot } from "./pt-BR/bot";

export type MobileCatalog = typeof consoleCatalogs extends Record<Locale, infer C> ? C : never;

function mergeDomain(
    consoleDomain: Record<string, string>,
    mobileDomain: Record<string, string>,
): Record<string, string> {
    return { ...consoleDomain, ...mobileDomain };
}

function mergeCatalog(locale: Locale, mobile: Record<string, Record<string, string>>): MobileCatalog {
    const base = consoleCatalogs[locale] as unknown as Record<string, Record<string, string>>;
    const merged: Record<string, Record<string, string>> = { ...base };
    for (const [domain, entries] of Object.entries(mobile)) {
        merged[domain] = mergeDomain(base[domain] ?? {}, entries);
    }
    return merged as MobileCatalog;
}

const enMobile: Record<string, Record<string, string>> = {
    auth: enAuth,
    shell: enShell,
    inbox: enInbox,
    conversation: enConversation,
    details: enDetails,
    internal: enInternal,
    bot: enBot,
};

const ptMobile: Record<string, Record<string, string>> = {
    auth: ptAuth,
    shell: ptShell,
    inbox: ptInbox,
    conversation: ptConversation,
    details: ptDetails,
    internal: ptInternal,
    bot: ptBot,
};

export const catalogs: Record<Locale, MobileCatalog> = {
    "en-US": mergeCatalog("en-US", enMobile),
    "pt-BR": mergeCatalog("pt-BR", ptMobile),
};

function flattenMobile(catalog: MobileCatalog): Record<string, string> {
    const flat: Record<string, string> = {};
    for (const [domain, entries] of Object.entries(catalog)) {
        for (const [name, value] of Object.entries(entries as Record<string, string>)) {
            flat[`${domain}.${name}`] = value;
        }
    }
    return flat;
}

export const flatCatalogs: Record<Locale, Record<string, string>> = {
    "en-US": { ...consoleFlatCatalogs["en-US"], ...flattenMobile(catalogs["en-US"]) },
    "pt-BR": { ...consoleFlatCatalogs["pt-BR"], ...flattenMobile(catalogs["pt-BR"]) },
};

