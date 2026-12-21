import type { BrowserContext, Route } from "@playwright/test";
import { bridgePost, e2eOutDir, readRunJson } from "../../../console/playwright/fixtures/bridge";

export interface AuthStubOrganization {
    org_id: string;
    name: string;
    roles: string[];
}

export interface AuthStubSeed {
    sub: string;
    name: string;
    email: string;
    password?: string;
    totpCode?: string;
    mfaRequired?: boolean;
    organizations: AuthStubOrganization[];
}

export interface AuthRoutesHandle {
    expire(): void;
    restore(): void;
    activeOrgId(): string;
    calls(): string[];
}

function bridgeUrlFromRun(): string {
    const fromEnv = (process.env.POPH_MOBILE_BRIDGE_URL ?? "").trim();
    if (fromEnv !== "") {
        return fromEnv;
    }
    return readRunJson(e2eOutDir()).bridgeUrl as string;
}

async function mintAccessToken(
    bridgeUrl: string,
    seed: AuthStubSeed,
    org: AuthStubOrganization,
): Promise<string> {
    const result = (await bridgePost(bridgeUrl, "/__e2e/bridge/mint", {
        user: {
            sub: seed.sub,
            name: seed.name,
            email: seed.email,
            roles: [...org.roles],
            tenant: org.org_id,
        },
        extra: { org_id: org.org_id, roles: [...org.roles] },
    })) as { token?: unknown };
    if (typeof result.token !== "string" || result.token === "") {
        throw new Error("identity bridge answered without a token");
    }
    return result.token;
}

function humanAuth(seed: AuthStubSeed, accessToken: string): Record<string, unknown> {
    return {
        access_token: accessToken,
        token_type: "Bearer",
        expires_in: 3600,
        user: {
            id: seed.sub,
            email: seed.email,
            display_name: seed.name,
            organizations: seed.organizations.map((org) => ({
                org_id: org.org_id,
                name: org.name,
                roles: [...org.roles],
            })),
        },
    };
}

async function fulfillJson(route: Route, status: number, value: unknown): Promise<void> {
    await route.fulfill({
        status,
        contentType: "application/json",
        body: JSON.stringify(value),
    });
}

function requestBody(route: Route): Record<string, unknown> {
    try {
        const body = route.request().postDataJSON() as unknown;
        return typeof body === "object" && body !== null && !Array.isArray(body)
            ? (body as Record<string, unknown>)
            : {};
    } catch {
        return {};
    }
}

export function authUserForOrganizations(
    organizations: AuthStubOrganization[],
    overrides?: Partial<Omit<AuthStubSeed, "organizations">>,
): AuthStubSeed {
    return {
        sub: overrides?.sub ?? "usr_e2e_mobile_owner",
        name: overrides?.name ?? "E2E Mobile Owner",
        email: overrides?.email ?? "owner@e2e.invalid",
        password: overrides?.password ?? "e2e-mobile-password",
        totpCode: overrides?.totpCode,
        mfaRequired: overrides?.mfaRequired ?? false,
        organizations: organizations.map((org) => ({
            org_id: org.org_id,
            name: org.name,
            roles: [...org.roles],
        })),
    };
}

export function twoOrganizationUser(
    first: AuthStubOrganization,
    second: AuthStubOrganization,
    overrides?: Partial<Omit<AuthStubSeed, "organizations">>,
): AuthStubSeed {
    return authUserForOrganizations([first, second], overrides);
}

export async function installAuthRoutes(
    context: BrowserContext,
    seed: AuthStubSeed,
    bridgeUrl: string = bridgeUrlFromRun(),
): Promise<AuthRoutesHandle> {
    if (seed.organizations.length === 0) {
        throw new Error("auth route stub needs at least one organization");
    }
    const state = {
        expired: false,
        activeOrgId: seed.organizations[0]?.org_id ?? "",
    };
    const seen: string[] = [];
    const activeOrg = (): AuthStubOrganization =>
        seed.organizations.find((org) => org.org_id === state.activeOrgId) ??
        seed.organizations[0] as AuthStubOrganization;
    const sessionExpired = async (route: Route): Promise<boolean> => {
        if (!state.expired) {
            return false;
        }
        await fulfillJson(route, 401, { code: "session_expired", message: "session expired" });
        return true;
    };

    await context.route(/\/v1\/auth\/login(?:\?.*)?$/, async (route) => {
        seen.push("POST /v1/auth/login");
        const body = requestBody(route);
        const totp = typeof body["totp_code"] === "string" ? body["totp_code"] : "";
        if (seed.mfaRequired === true && totp !== (seed.totpCode ?? "123456")) {
            await fulfillJson(route, 401, { code: "mfa_required", message: "mfa required" });
            return;
        }
        if (
            seed.password !== undefined &&
            typeof body["password"] === "string" &&
            body["password"] !== seed.password
        ) {
            await fulfillJson(route, 401, {
                code: "invalid_credentials",
                message: "invalid credentials",
            });
            return;
        }
        if (typeof body["email"] === "string" && body["email"] !== seed.email) {
            await fulfillJson(route, 401, {
                code: "invalid_credentials",
                message: "invalid credentials",
            });
            return;
        }
        const org = activeOrg();
        await fulfillJson(route, 200, humanAuth(seed, await mintAccessToken(bridgeUrl, seed, org)));
    });

    await context.route(/\/v1\/auth\/signup(?:\?.*)?$/, async (route) => {
        seen.push("POST /v1/auth/signup");
        const body = requestBody(route);
        const orgName =
            typeof body["organization_name"] === "string" && body["organization_name"] !== ""
                ? body["organization_name"]
                : activeOrg().name;
        if (seed.organizations.length === 0) {
            await fulfillJson(route, 400, { code: "invalid_request", message: "missing organization" });
            return;
        }
        const base = seed.organizations[0] as AuthStubOrganization;
        const org: AuthStubOrganization = { ...base, name: orgName, roles: [...base.roles] };
        await fulfillJson(route, 201, humanAuth(seed, await mintAccessToken(bridgeUrl, seed, org)));
    });

    await context.route(/\/v1\/auth\/password\/forgot(?:\?.*)?$/, async (route) => {
        seen.push("POST /v1/auth/password/forgot");
        await fulfillJson(route, 200, {});
    });

    await context.route(/\/v1\/auth\/password\/reset(?:\?.*)?$/, async (route) => {
        seen.push("POST /v1/auth/password/reset");
        await fulfillJson(route, 200, {});
    });

    await context.route(/\/v1\/auth\/refresh(?:\?.*)?$/, async (route) => {
        seen.push("POST /v1/auth/refresh");
        if (await sessionExpired(route)) {
            return;
        }
        const org = activeOrg();
        await fulfillJson(route, 200, humanAuth(seed, await mintAccessToken(bridgeUrl, seed, org)));
    });

    await context.route(/\/v1\/auth\/switch-org(?:\?.*)?$/, async (route) => {
        seen.push("POST /v1/auth/switch-org");
        if (await sessionExpired(route)) {
            return;
        }
        const body = requestBody(route);
        const requested =
            typeof body["org_id"] === "string"
                ? body["org_id"]
                : typeof body["tenant"] === "string"
                  ? body["tenant"]
                  : "";
        if (requested !== "" && seed.organizations.some((org) => org.org_id === requested)) {
            state.activeOrgId = requested;
        }
        const org = activeOrg();
        const token = await mintAccessToken(bridgeUrl, seed, org);
        await fulfillJson(route, 200, {
            access_token: token,
            token_type: "Bearer",
            expires_in: 3600,
        });
    });

    await context.route(/\/v1\/auth\/reauthenticate(?:\?.*)?$/, async (route) => {
        seen.push("POST /v1/auth/reauthenticate");
        if (await sessionExpired(route)) {
            return;
        }
        const org = activeOrg();
        const now = Math.floor(Date.now() / 1000);
        const token = await mintAccessToken(bridgeUrl, seed, org);
        await fulfillJson(route, 200, {
            reauth_token: token,
            auth_time: new Date(now * 1000).toISOString(),
            expires_at: new Date((now + 3600) * 1000).toISOString(),
            user: { id: seed.sub, display_name: seed.name, email: seed.email },
            organizations: seed.organizations.map((item) => ({
                id: item.org_id,
                name: item.name,
                roles: [...item.roles],
            })),
        });
    });

    await context.route(/\/v1\/auth\/logout(?:\?.*)?$/, async (route) => {
        seen.push("POST /v1/auth/logout");
        state.expired = true;
        await route.fulfill({ status: 204, body: "" });
    });

    return {
        expire: () => {
            state.expired = true;
        },
        restore: () => {
            state.expired = false;
        },
        activeOrgId: () => state.activeOrgId,
        calls: () => [...seen],
    };
}
