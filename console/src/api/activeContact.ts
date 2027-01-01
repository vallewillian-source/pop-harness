import type { components } from "./schema";
import { ApiError, request } from "./client";

export type ActiveContactTarget = components["schemas"]["ActiveContactTargetBody"];
export type ActiveContactTargetRef = components["schemas"]["ActiveContactTargetJson"];
export type ActiveContactDestination = components["schemas"]["ActiveContactDestinationBody"];
export type ActiveContactExistingChoice = components["schemas"]["ActiveContactExistingBody"];
export type ActiveContactCheckBody = components["schemas"]["ActiveContactCheckBody"];
export type ActiveContactOpenBody = components["schemas"]["ActiveContactOpenBody"];
export type ActiveContactTargets = components["schemas"]["ActiveContactTargetsJson"];
export type ActiveContactSection = components["schemas"]["ActiveContactSectionJson"];
export type ActiveContactListItem = components["schemas"]["ActiveContactListItemJson"];
export type ActiveContactOrigin = components["schemas"]["ActiveContactOriginJson"];
export type ActiveContactCheckResult = components["schemas"]["ActiveContactCheckJson"];
export type ActiveContactContact = components["schemas"]["ActiveContactContactJson"];
export type ActiveContactChannel = components["schemas"]["ActiveContactChannelJson"];
export type ActiveContactExisting = components["schemas"]["ActiveContactExistingJson"];
export type ActiveContactDepartment = components["schemas"]["ActiveContactDepartmentJson"];
export type ActiveContactAttendant = components["schemas"]["ActiveContactAttendantJson"];
export type ActiveContactAssistant = components["schemas"]["ActiveContactAssistantJson"];
export type ActiveContactOpened = components["schemas"]["ActiveContactOpenedJson"];

export const ACTIVE_CONTACT_OPENED_OUTCOMES = [
    "created",
    "reopened",
    "taken_over",
    "unchanged",
] as const;

export type ActiveContactOpenedOutcome = (typeof ACTIVE_CONTACT_OPENED_OUTCOMES)[number];

export const ACTIVE_CONTACT_ERROR_CODES = [
    "invalid_phone",
    "not_on_channel",
    "channel_check_failed",
    "channel_disconnected",
    "not_compatible",
    "rate_limited",
    "conversation_changed",
    "actor_required",
    "assistant_unavailable",
] as const;

export type ActiveContactErrorCode = (typeof ACTIVE_CONTACT_ERROR_CODES)[number];

export type ListActiveContactTargetsParams = {
    q?: string;
    source?: string | null;
    cursor?: string | null;
    limit?: number;
    signal?: AbortSignal;
};

export type ActiveContactRequestOptions = {
    signal?: AbortSignal;
};

export function activeContactBase(orgId: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(orgId)}/active-contact`;
}

export function activeContactTargetsPath(
    orgId: string,
    params: ListActiveContactTargetsParams = {},
): string {
    const query = new URLSearchParams();
    const term = params.q?.trim() ?? "";
    if (term !== "") query.set("q", term);
    const source = params.source?.trim() ?? "";
    if (source !== "") query.set("source", source);
    const cursor = params.cursor?.trim() ?? "";
    if (cursor !== "") query.set("cursor", cursor);
    if (params.limit !== undefined && Number.isFinite(params.limit) && params.limit > 0) {
        query.set("limit", String(Math.floor(params.limit)));
    }
    const suffix = query.toString();
    const base = `${activeContactBase(orgId)}/targets`;
    return suffix === "" ? base : `${base}?${suffix}`;
}

export async function listActiveContactTargets(
    orgId: string,
    params: ListActiveContactTargetsParams = {},
): Promise<ActiveContactTargets> {
    const result = await request<ActiveContactTargets>(activeContactTargetsPath(orgId, params), {
        signal: params.signal,
    });
    return { sections: result.sections ?? [] };
}

export async function checkActiveContact(
    orgId: string,
    body: ActiveContactCheckBody,
    options: ActiveContactRequestOptions = {},
): Promise<ActiveContactCheckResult> {
    return request<ActiveContactCheckResult>(`${activeContactBase(orgId)}/check`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(body),
        signal: options.signal,
    });
}

export async function openActiveContact(
    orgId: string,
    body: ActiveContactOpenBody,
    options: ActiveContactRequestOptions = {},
): Promise<ActiveContactOpened> {
    return request<ActiveContactOpened>(activeContactBase(orgId), {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(body),
        signal: options.signal,
    });
}

export function isActiveContactErrorCode(value: unknown): value is ActiveContactErrorCode {
    return (
        typeof value === "string" && (ACTIVE_CONTACT_ERROR_CODES as readonly string[]).includes(value)
    );
}

export function activeContactErrorCode(error: unknown): ActiveContactErrorCode | null {
    if (error instanceof ApiError) {
        return isActiveContactErrorCode(error.code) ? error.code : null;
    }
    if (error !== null && typeof error === "object" && "code" in error) {
        const code = (error as { code?: unknown }).code;
        return isActiveContactErrorCode(code) ? code : null;
    }
    return null;
}

function isRecord(value: unknown): value is Record<string, unknown> {
    return value !== null && typeof value === "object" && !Array.isArray(value);
}

function activeContactDetails(error: unknown): Record<string, unknown> | null {
    if (error instanceof ApiError) {
        return isRecord(error.details) ? error.details : null;
    }
    if (error !== null && typeof error === "object" && "details" in error) {
        const details = (error as { details?: unknown }).details;
        return isRecord(details) ? details : null;
    }
    return null;
}

export function disconnectedIntegrationId(error: unknown): string | null {
    const details = activeContactDetails(error);
    if (details === null) return null;
    const integrationId = details["integration_id"];
    return typeof integrationId === "string" && integrationId.trim() !== ""
        ? integrationId
        : null;
}

function parseDepartment(value: unknown): ActiveContactDepartment | null {
    if (!isRecord(value)) return null;
    const id = value["id"];
    const name = value["name"];
    if (typeof id !== "string" || id === "") return null;
    if (typeof name !== "string") return null;
    return { id, name };
}

function parseAttendant(value: unknown): ActiveContactAttendant | null {
    if (!isRecord(value)) return null;
    const kind = value["kind"];
    if (typeof kind !== "string" || kind === "") return null;
    const name = value["name"];
    if (name !== undefined && name !== null && typeof name !== "string") return null;
    return { kind, name: typeof name === "string" ? name : null };
}

export function parseActiveContactExisting(value: unknown): ActiveContactExisting | null {
    if (!isRecord(value)) return null;
    const conversationId = value["conversation_id"];
    const scope = value["scope"];
    const version = value["version"];
    const status = value["status"];
    if (typeof conversationId !== "string" || conversationId === "") return null;
    if (typeof scope !== "string" || scope === "") return null;
    if (typeof version !== "number" || !Number.isFinite(version) || version < 0) return null;
    if (typeof status !== "string" || status === "") return null;
    let department: ActiveContactDepartment | null = null;
    const rawDepartment = value["department"];
    if (rawDepartment !== undefined && rawDepartment !== null) {
        department = parseDepartment(rawDepartment);
        if (department === null) return null;
    }
    let attendant: ActiveContactAttendant | null = null;
    const rawAttendant = value["attended_by"];
    if (rawAttendant !== undefined && rawAttendant !== null) {
        attendant = parseAttendant(rawAttendant);
        if (attendant === null) return null;
    }
    return {
        conversation_id: conversationId,
        scope,
        version,
        status,
        department,
        attended_by: attendant,
    };
}

export function conversationChangedExisting(error: unknown): ActiveContactExisting | null {
    const details = activeContactDetails(error);
    if (details === null) return null;
    return parseActiveContactExisting(details["existing"]);
}
