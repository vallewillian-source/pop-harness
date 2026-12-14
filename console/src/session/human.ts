import { ApiError } from "../api/client";
import { translate } from "../i18n";

export type HumanOrganization = {
    org_id: string;
    name: string;
    roles: string[];
};

export type HumanUser = {
    id: string;
    email: string;
    display_name: string;
    organizations: HumanOrganization[];
};

export type HumanAuth = {
    access_token: string;
    token_type: string;
    expires_in: number;
    user: HumanUser;
};

export const AUTH_BASE = (import.meta.env.VITE_AUTH_BASE ?? "").trim().replace(/\/+$/, "");

function endpoint(path: string): string {
    return `${AUTH_BASE}${path}`;
}

function networkError(reason: unknown): ApiError {
    const text = reason instanceof Error ? reason.message : String(reason);
    return new ApiError(0, "network", translate("client.networkError", { reason: text }));
}

async function parse<T>(response: Response): Promise<T> {
    const text = await response.text();
    let body: unknown = undefined;
    if (text !== "") {
        try {
            body = JSON.parse(text);
        } catch {
            body = undefined;
        }
    }
    if (!response.ok) {
        const payload = body as { code?: unknown; message?: unknown; error?: unknown } | undefined;
        const status = response.status;
        const code =
            typeof payload?.code === "string"
                ? payload.code
                : typeof payload?.error === "string"
                  ? payload.error
                  : `http_${status}`;
        const message =
            typeof payload?.message === "string" && payload.message !== ""
                ? payload.message
                : typeof payload?.error === "string" && payload.error !== ""
                  ? payload.error
                  : translate("client.httpError", { status });
        const field = typeof (body as { field?: unknown } | undefined)?.field === "string"
            ? (body as { field: string }).field
            : undefined;
        throw new ApiError(status, code, message, field === undefined ? undefined : { field });
    }
    return body as T;
}

export function errorField(error: unknown): string | null {
    if (!(error instanceof ApiError)) return null;
    const details = error.details as { field?: unknown } | undefined;
    return typeof details?.field === "string" ? details.field : null;
}

function result(value: unknown): HumanAuth {
    const body = value as Partial<HumanAuth> | undefined;
    if (typeof body?.access_token !== "string" || body.access_token === "") {
        throw new ApiError(500, "invalid_response", translate("login.unexpectedError"));
    }
    const user = body.user;
    if (
        user === undefined ||
        typeof user.id !== "string" ||
        !Array.isArray(user.organizations)
    ) {
        throw new ApiError(500, "invalid_response", translate("login.unexpectedError"));
    }
    return {
        access_token: body.access_token,
        token_type: typeof body.token_type === "string" ? body.token_type : "Bearer",
        expires_in: typeof body.expires_in === "number" ? body.expires_in : 0,
        user: {
            id: user.id,
            email: typeof user.email === "string" ? user.email : "",
            display_name: typeof user.display_name === "string" ? user.display_name : "",
            organizations: user.organizations.filter(
                (item): item is HumanOrganization =>
                    item !== null &&
                    typeof item === "object" &&
                    typeof item.org_id === "string" &&
                    Array.isArray(item.roles),
            ),
        },
    };
}

export async function loginWithPassword(
    email: string,
    password: string,
    totpCode?: string,
): Promise<HumanAuth> {
    let response: Response;
    try {
        response = await fetch(endpoint("/v1/auth/login"), {
            method: "POST",
            credentials: "include",
            headers: { "content-type": "application/json", accept: "application/json" },
            body: JSON.stringify(
                totpCode ? { email, password, totp_code: totpCode } : { email, password },
            ),
        });
    } catch (error) {
        throw networkError(error);
    }
    return result(await parse<unknown>(response));
}

export type SignupPayload = {
    organization_name: string;
    display_name: string;
    email: string;
    password: string;
    accept_terms: boolean;
    /** Identity-service plan key (starter/growth/operations) chosen on the site. */
    plan_key?: string;
    /** Identity-service billing cycle (monthly/annual) chosen on the site. */
    billing_cycle?: string;
};

export async function signupWithPassword(payload: SignupPayload): Promise<HumanAuth> {
    let response: Response;
    try {
        response = await fetch(endpoint("/v1/auth/signup"), {
            method: "POST",
            credentials: "include",
            headers: { "content-type": "application/json", accept: "application/json" },
            body: JSON.stringify(payload),
        });
    } catch (error) {
        throw networkError(error);
    }
    return result(await parse<unknown>(response));
}

export async function requestPasswordReset(email: string): Promise<void> {
    let response: Response;
    try {
        response = await fetch(endpoint("/v1/auth/password/forgot"), {
            method: "POST",
            credentials: "include",
            headers: { "content-type": "application/json", accept: "application/json" },
            body: JSON.stringify({ email }),
        });
    } catch (error) {
        throw networkError(error);
    }
    await parse<unknown>(response);
}

export async function resetPassword(token: string, newPassword: string): Promise<void> {
    let response: Response;
    try {
        response = await fetch(endpoint("/v1/auth/password/reset"), {
            method: "POST",
            credentials: "include",
            headers: { "content-type": "application/json", accept: "application/json" },
            body: JSON.stringify({ token, new_password: newPassword }),
        });
    } catch (error) {
        throw networkError(error);
    }
    await parse<unknown>(response);
}

let refreshPending: Promise<HumanAuth> | null = null;

export async function refreshHumanSession(): Promise<HumanAuth> {
    if (refreshPending !== null) return refreshPending;
    refreshPending = performRefresh().finally(() => {
        refreshPending = null;
    });
    return refreshPending;
}

async function performRefresh(): Promise<HumanAuth> {
    let response: Response;
    try {
        response = await fetch(endpoint("/v1/auth/refresh"), {
            method: "POST",
            credentials: "include",
            headers: { accept: "application/json" },
        });
    } catch (error) {
        throw networkError(error);
    }
    return result(await parse<unknown>(response));
}

export type SwitchOrgResult = {
    access_token: string;
    token_type: string;
    expires_in: number;
};

export async function switchOrg(tenantId: string, accessToken: string): Promise<SwitchOrgResult> {
    let response: Response;
    try {
        response = await fetch(endpoint("/v1/auth/switch-org"), {
            method: "POST",
            credentials: "include",
            headers: {
                "content-type": "application/json",
                accept: "application/json",
                authorization: `Bearer ${accessToken}`,
            },
            body: JSON.stringify({ org_id: tenantId }),
        });
    } catch (error) {
        throw networkError(error);
    }
    const body = (await parse<unknown>(response)) as Partial<SwitchOrgResult> | undefined;
    if (typeof body?.access_token !== "string" || body.access_token === "") {
        throw new ApiError(500, "invalid_response", translate("login.unexpectedError"));
    }
    return {
        access_token: body.access_token,
        token_type: typeof body.token_type === "string" ? body.token_type : "Bearer",
        expires_in: typeof body.expires_in === "number" ? body.expires_in : 0,
    };
}

export async function waitForPendingRefresh(): Promise<void> {
    if (refreshPending === null) return;
    try {
        await refreshPending;
    } catch {
        return;
    }
}

export type ReauthOrganization = {
    id: string;
    name: string;
    roles: string[];
};

export type HumanReauth = {
    reauth_token: string;
    auth_time: string;
    expires_at: string;
    user: {
        id: string;
        display_name: string;
        email: string;
    };
    organizations: ReauthOrganization[];
};

export type ReauthPurpose = "link" | "elevated" | "service_credential" | "support_grant";

export async function reauthenticateHuman(
    email: string,
    password: string,
    purpose: ReauthPurpose = "elevated",
): Promise<HumanReauth> {
    let response: Response;
    try {
        response = await fetch(endpoint("/v1/auth/reauthenticate"), {
            method: "POST",
            credentials: "include",
            headers: { "content-type": "application/json", accept: "application/json" },
            body: JSON.stringify({ email: email, password: password, purpose: purpose }),
        });
    } catch (error) {
        throw networkError(error);
    }
    const body = (await parse<unknown>(response)) as Partial<HumanReauth> | undefined;
    if (typeof body?.reauth_token !== "string" || body.reauth_token === "") {
        throw new ApiError(500, "invalid_response", translate("login.unexpectedError"));
    }
    return {
        reauth_token: body.reauth_token,
        auth_time: typeof body.auth_time === "string" ? body.auth_time : "",
        expires_at: typeof body.expires_at === "string" ? body.expires_at : "",
        user: {
            id: typeof body.user?.id === "string" ? body.user.id : "",
            display_name:
                typeof body.user?.display_name === "string" ? body.user.display_name : "",
            email: typeof body.user?.email === "string" ? body.user.email : "",
        },
        organizations: Array.isArray(body.organizations)
            ? body.organizations.filter(
                  (item): item is ReauthOrganization =>
                      item !== null &&
                      typeof item === "object" &&
                      typeof item.id === "string" &&
                      Array.isArray(item.roles),
              )
            : [],
    };
}

export function reauthAuthTime(value: string): number | null {
    const parsed = Date.parse(value);
    if (!Number.isFinite(parsed)) return null;
    return Math.floor(parsed / 1000);
}

export async function logoutHumanSession(accessToken: string): Promise<void> {
    try {
        await fetch(endpoint("/v1/auth/logout"), {
            method: "POST",
            credentials: "include",
            headers: { authorization: `Bearer ${accessToken}`, accept: "application/json" },
        });
    } catch {
        return;
    }
}
