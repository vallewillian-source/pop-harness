import { createPrivateKey, generateKeyPairSync, randomUUID, sign } from "node:crypto";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { BrowserContext } from "@playwright/test";

export type E2eUser = {
    sub: string;
    name: string;
    email: string;
    roles: string[];
    tenant: string;
};

export type E2eOrgMembership = {
    tenant: string;
    name: string;
    roles: string[];
};

export type MintExtra = {
    org_id?: string;
    roles?: string[];
    scope?: string[];
    name?: string;
    sid?: string;
    jti?: string;
    iat?: number;
    nbf?: number;
    exp?: number;
    auth_time?: number;
    [claim: string]: unknown;
};

export type Identity = {
    issuer: string;
    audience: string;
    jwksFile: string;
    mint(user: E2eUser, extra?: MintExtra): string;
    loginAs(context: BrowserContext, user: E2eUser, orgs: E2eOrgMembership[]): Promise<void>;
    expire(context: BrowserContext): void;
};

type SessionState = {
    user: E2eUser;
    orgs: E2eOrgMembership[];
    activeTenant: string;
    expired: boolean;
};

const ISSUER = "https://e2e-issuer.pop-harness.test";
const AUDIENCE = "pop-harness-e2e";
const KEY_ID = "e2e-key-1";
const TOKEN_TTL_SECONDS = 3600;

function encodeJson(value: unknown): string {
    return Buffer.from(JSON.stringify(value)).toString("base64url");
}

function membershipTenant(membership: E2eOrgMembership): string {
    const candidate = membership as E2eOrgMembership & { org_id?: string };
    return candidate.tenant ?? candidate.org_id ?? "";
}

function normalizeMemberships(user: E2eUser, orgs: E2eOrgMembership[]): E2eOrgMembership[] {
    if (orgs.length > 0) {
        return orgs.map((membership) => ({
            tenant: membershipTenant(membership),
            name: membership.name,
            roles: [...membership.roles],
        }));
    }
    return [{ tenant: user.tenant, name: user.tenant, roles: [...user.roles] }];
}

function membershipRoles(state: SessionState, tenant: string): string[] {
    const membership = state.orgs.find((candidate) => candidate.tenant === tenant);
    return membership ? [...membership.roles] : [...state.user.roles];
}

export async function createIdentity(): Promise<Identity> {
    const pair = generateKeyPairSync("ed25519");
    const publicJwk = pair.publicKey.export({ format: "jwk" });
    const privateKey = createPrivateKey(pair.privateKey.export({ type: "pkcs8", format: "pem" }));
    const directory = mkdtempSync(join(tmpdir(), "poph-e2e-identity-"));
    const jwksFile = join(directory, "jwks.json");
    const jwks = {
        keys: [
            {
                kty: "OKP",
                crv: "Ed25519",
                x: publicJwk.x,
                kid: KEY_ID,
                use: "sig",
                alg: "EdDSA",
            },
        ],
    };
    writeFileSync(jwksFile, JSON.stringify(jwks), { mode: 0o644 });

    function mint(user: E2eUser, extra: MintExtra = {}): string {
        const now = Math.floor(Date.now() / 1000);
        const claims: Record<string, unknown> = {
            iss: ISSUER,
            aud: [AUDIENCE],
            sub: user.sub,
            org_id: extra.org_id ?? user.tenant,
            roles: extra.roles ?? [...user.roles],
            scope: extra.scope ?? [],
            name: extra.name ?? user.name,
            sid: extra.sid ?? `sid-${user.sub}`,
            jti: extra.jti ?? `jti-${randomUUID()}`,
            iat: extra.iat ?? now,
            nbf: extra.nbf ?? now - 30,
            exp: extra.exp ?? now + TOKEN_TTL_SECONDS,
            auth_time: extra.auth_time ?? now,
        };
        for (const [key, value] of Object.entries(extra)) {
            claims[key] = value;
        }
        const header = encodeJson({ alg: "EdDSA", typ: "JWT", kid: KEY_ID });
        const payload = encodeJson(claims);
        const input = `${header}.${payload}`;
        const signature = sign(null, Buffer.from(input), privateKey).toString("base64url");
        return `${input}.${signature}`;
    }

    const sessions = new Map<BrowserContext, SessionState>();

    function humanAuth(state: SessionState, accessToken: string) {
        return {
            access_token: accessToken,
            token_type: "Bearer",
            expires_in: TOKEN_TTL_SECONDS,
            user: {
                id: state.user.sub,
                email: state.user.email,
                display_name: state.user.name,
                organizations: state.orgs.map((membership) => ({
                    org_id: membership.tenant,
                    name: membership.name,
                    roles: [...membership.roles],
                })),
            },
        };
    }

    async function loginAs(
        context: BrowserContext,
        user: E2eUser,
        orgs: E2eOrgMembership[],
    ): Promise<void> {
        const memberships = normalizeMemberships(user, orgs);
        const state: SessionState = {
            user,
            orgs: memberships,
            activeTenant: memberships[0]?.tenant ?? user.tenant,
            expired: false,
        };
        sessions.set(context, state);

        await context.route(/\/v1\/auth\/refresh(?:\?.*)?$/, async (route) => {
            if (state.expired) {
                await route.fulfill({
                    status: 401,
                    contentType: "application/json",
                    body: JSON.stringify({ code: "session_expired", message: "session expired" }),
                });
                return;
            }
            const token = mint(user, {
                org_id: state.activeTenant,
                roles: membershipRoles(state, state.activeTenant),
            });
            await route.fulfill({
                status: 200,
                contentType: "application/json",
                body: JSON.stringify(humanAuth(state, token)),
            });
        });

        await context.route(/\/v1\/auth\/logout(?:\?.*)?$/, async (route) => {
            state.expired = true;
            await route.fulfill({ status: 204, body: "" });
        });

        await context.route(/\/v1\/auth\/switch-org(?:\?.*)?$/, async (route) => {
            if (state.expired) {
                await route.fulfill({
                    status: 401,
                    contentType: "application/json",
                    body: JSON.stringify({ code: "session_expired", message: "session expired" }),
                });
                return;
            }
            let requested = "";
            try {
                const body = route.request().postDataJSON() as { org_id?: unknown; tenant?: unknown };
                requested =
                    typeof body?.org_id === "string"
                        ? body.org_id
                        : typeof body?.tenant === "string"
                          ? body.tenant
                          : "";
            } catch {
                requested = "";
            }
            if (requested !== "") {
                state.activeTenant = requested;
            }
            const token = mint(user, {
                org_id: state.activeTenant,
                roles: membershipRoles(state, state.activeTenant),
            });
            await route.fulfill({
                status: 200,
                contentType: "application/json",
                body: JSON.stringify({
                    access_token: token,
                    token_type: "Bearer",
                    expires_in: TOKEN_TTL_SECONDS,
                }),
            });
        });

        await context.route(/\/v1\/auth\/reauthenticate(?:\?.*)?$/, async (route) => {
            const now = Math.floor(Date.now() / 1000);
            const token = mint(user, {
                org_id: state.activeTenant,
                roles: membershipRoles(state, state.activeTenant),
                auth_time: now,
            });
            await route.fulfill({
                status: 200,
                contentType: "application/json",
                body: JSON.stringify({
                    reauth_token: token,
                    auth_time: new Date(now * 1000).toISOString(),
                    expires_at: new Date((now + TOKEN_TTL_SECONDS) * 1000).toISOString(),
                    user: {
                        id: user.sub,
                        display_name: user.name,
                        email: user.email,
                    },
                    organizations: state.orgs.map((membership) => ({
                        id: membership.tenant,
                        name: membership.name,
                        roles: [...membership.roles],
                    })),
                }),
            });
        });
    }

    function expire(context: BrowserContext): void {
        const state = sessions.get(context);
        if (state) {
            state.expired = true;
        }
    }

    return {
        issuer: ISSUER,
        audience: AUDIENCE,
        jwksFile,
        mint,
        loginAs,
        expire,
    };
}
