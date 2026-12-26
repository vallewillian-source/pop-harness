import type { components } from "./schema";
import { request } from "./client";

export type ContactItem = components["schemas"]["ContactItemJson"];
export type ContactDetail = components["schemas"]["ContactDetailJson"];
export type ContactLetter = components["schemas"]["ContactLetterJson"];
export type ContactsList = components["schemas"]["ContactsListJson"];
export type ContactSource = components["schemas"]["ContactSourceJson"];
export type ContactSyncState = components["schemas"]["ContactSyncJson"];
export type ContactChannel = components["schemas"]["ContactChannelJson"];
export type StartConversationBody = components["schemas"]["StartConversationBody"];
export type StartedConversation = components["schemas"]["StartedConversationJson"];
export type ContactRefreshResult = components["schemas"]["ContactDetailJson"];

export const CONTACTS_PAGE_LIMIT = 100;
export const CONTACTS_PAGE_LIMIT_MAX = 200;

export type ListContactsParams = {
    integrationId?: string | null;
    q?: string;
    offset?: number;
    limit?: number;
    signal?: AbortSignal;
};

export type ContactRequestOptions = {
    signal?: AbortSignal;
};

function orgBase(orgId: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(orgId)}/contacts`;
}

function contactBase(orgId: string, contactId: string): string {
    return `${orgBase(orgId)}/${encodeURIComponent(contactId)}`;
}

export function listContactsPath(orgId: string, params: ListContactsParams = {}): string {
    const query = new URLSearchParams();
    if (params.integrationId) query.set("integration_id", params.integrationId);
    const term = params.q?.trim() ?? "";
    if (term !== "") query.set("q", term);
    if (params.offset !== undefined && params.offset > 0) query.set("offset", String(params.offset));
    if (params.limit !== undefined) query.set("limit", String(params.limit));
    const suffix = query.toString();
    return suffix === "" ? orgBase(orgId) : `${orgBase(orgId)}?${suffix}`;
}

export async function listContacts(orgId: string, params: ListContactsParams = {}): Promise<ContactsList> {
    return request<ContactsList>(listContactsPath(orgId, params), {
        signal: params.signal,
    });
}

export async function listContactSources(
    orgId: string,
    options: ContactRequestOptions = {},
): Promise<ContactSource[]> {
    const result = await request<components["schemas"]["ContactSourcesJson"]>(`${orgBase(orgId)}/sources`, {
        signal: options.signal,
    });
    return result.items ?? [];
}

export async function getContact(
    orgId: string,
    contactId: string,
    options: ContactRequestOptions = {},
): Promise<ContactDetail> {
    return request<ContactDetail>(contactBase(orgId, contactId), { signal: options.signal });
}

export async function requestContactSync(orgId: string, integrationId: string): Promise<boolean> {
    const result = await request<components["schemas"]["ContactSyncAcceptedJson"]>(`${orgBase(orgId)}/sync`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ integration_id: integrationId }),
    });
    return result.requested === true;
}

export async function listContactChannels(
    orgId: string,
    contactId: string,
    options: ContactRequestOptions = {},
): Promise<ContactChannel[]> {
    const result = await request<components["schemas"]["ContactChannelsJson"]>(
        `${contactBase(orgId, contactId)}/channels`,
        { signal: options.signal },
    );
    return result.items ?? [];
}

export async function startContactConversation(
    orgId: string,
    contactId: string,
    body: StartConversationBody,
): Promise<StartedConversation> {
    return request<StartedConversation>(`${contactBase(orgId, contactId)}/conversations`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(body),
    });
}

export async function refreshContact(
    orgId: string,
    contactId: string,
    options: ContactRequestOptions = {},
): Promise<ContactRefreshResult> {
    return request<ContactRefreshResult>(`${contactBase(orgId, contactId)}/refresh`, {
        method: "POST",
        signal: options.signal,
    });
}

export const CONTACTS_CHANGED_EVENT = "contacts.changed";

export type ContactsChangedEvent = {
    scope: "org" | "channel";
    integrationId: string | null;
};

export function parseContactsChanged(event: {
    kind: string;
    data: Record<string, unknown>;
}): ContactsChangedEvent | null {
    if (event.kind !== CONTACTS_CHANGED_EVENT) return null;
    const scope = event.data["scope"];
    if (scope !== "org" && scope !== "channel") return null;
    const integrationId = event.data["integration_id"];
    return {
        scope,
        integrationId: typeof integrationId === "string" && integrationId !== "" ? integrationId : null,
    };
}

export function contactsChangedMatches(
    changed: ContactsChangedEvent,
    integrationId: string | null,
): boolean {
    if (changed.scope === "org") return integrationId === null;
    return integrationId !== null && changed.integrationId === integrationId;
}
