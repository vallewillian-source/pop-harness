import { ApiError, request } from "../../../api/client";
import type { HumanAuth, HumanOrganization, HumanUser } from "../../../session/human";

export type InvitationPreview = {
    organization: { id: string; name: string };
    role: string;
    expires_at: string | number;
    email: string;
};

export type AcceptInvitationPayload = {
    token: string;
    display_name?: string;
    password?: string;
};

type PreviewBody = {
    invitation?: unknown;
};

function invalidResponse(): ApiError {
    return new ApiError(500, "invalid_response", "the invitation response is incomplete");
}

function readText(value: unknown): string {
    return typeof value === "string" ? value : "";
}

function readOrganization(value: unknown): { id: string; name: string } | null {
    if (value === null || typeof value !== "object") return null;
    const candidate = value as { id?: unknown; name?: unknown };
    if (typeof candidate.id !== "string" || candidate.id === "") return null;
    return { id: candidate.id, name: readText(candidate.name) };
}

function readExpiry(value: unknown): string | number | null {
    if (typeof value === "number" && Number.isFinite(value)) return value;
    if (typeof value === "string" && value !== "") return value;
    return null;
}

function readRole(value: unknown): string | null {
    if (typeof value === "string" && value !== "") return value;
    if (Array.isArray(value)) {
        const roles = value.filter((item): item is string => typeof item === "string" && item !== "");
        if (roles.length > 0) return roles.join(", ");
    }
    return null;
}

function readPreview(value: unknown): InvitationPreview | null {
    if (value === null || typeof value !== "object") return null;
    const candidate = value as {
        organization?: unknown;
        role?: unknown;
        expires_at?: unknown;
        email?: unknown;
    };
    const organization = readOrganization(candidate.organization);
    const role = readRole(candidate.role);
    const expires = readExpiry(candidate.expires_at);
    if (organization === null || role === null || expires === null) return null;
    return {
        organization,
        role,
        expires_at: expires,
        email: readText(candidate.email),
    };
}

function readOrganizationEntry(value: unknown): HumanOrganization | null {
    if (value === null || typeof value !== "object") return null;
    const candidate = value as { org_id?: unknown; name?: unknown; roles?: unknown };
    if (typeof candidate.org_id !== "string" || !Array.isArray(candidate.roles)) return null;
    return {
        org_id: candidate.org_id,
        name: readText(candidate.name),
        roles: candidate.roles.filter((role): role is string => typeof role === "string"),
    };
}

function readUser(value: unknown): HumanUser | null {
    if (value === null || typeof value !== "object") return null;
    const candidate = value as {
        id?: unknown;
        email?: unknown;
        display_name?: unknown;
        organizations?: unknown;
    };
    if (typeof candidate.id !== "string" || !Array.isArray(candidate.organizations)) return null;
    return {
        id: candidate.id,
        email: readText(candidate.email),
        display_name: readText(candidate.display_name),
        organizations: candidate.organizations
            .map(readOrganizationEntry)
            .filter((item): item is HumanOrganization => item !== null),
    };
}

function readHumanAuth(value: unknown): HumanAuth {
    if (value === null || typeof value !== "object") throw invalidResponse();
    const candidate = value as {
        access_token?: unknown;
        token_type?: unknown;
        expires_in?: unknown;
        user?: unknown;
    };
    const user = readUser(candidate.user);
    if (typeof candidate.access_token !== "string" || candidate.access_token === "" || user === null) {
        throw invalidResponse();
    }
    return {
        access_token: candidate.access_token,
        token_type: typeof candidate.token_type === "string" ? candidate.token_type : "Bearer",
        expires_in: typeof candidate.expires_in === "number" ? candidate.expires_in : 0,
        user,
    };
}

export async function previewInvitation(token: string): Promise<InvitationPreview> {
    const body = await request<PreviewBody>(
        "/v1/directory/invitations/preview",
        {
            method: "POST",
            credentials: "include",
            body: JSON.stringify({ token }),
        },
        { closeSession: false },
    );
    const invitation = readPreview(body?.invitation);
    if (invitation === null) throw invalidResponse();
    return invitation;
}

export async function acceptInvitation(payload: AcceptInvitationPayload): Promise<HumanAuth> {
    const body = await request<unknown>(
        "/v1/directory/invitations/accept",
        {
            method: "POST",
            credentials: "include",
            body: JSON.stringify(payload),
        },
        { closeSession: false },
    );
    return readHumanAuth(body);
}
