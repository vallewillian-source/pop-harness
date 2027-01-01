import { randomUUID } from "node:crypto";
import { basename } from "node:path";
import {
    expect,
    test as base,
    type BrowserContext,
    type BrowserContextOptions,
    type Page,
} from "@playwright/test";
import { ApiClient } from "../harness/api";
import { startHarness, type Harness } from "../harness/poph";
import { createOrg } from "../harness/seed";
import type {
    EvolutionSink,
    InboundMediaOptions,
    InboundReactionOptions,
    InboundTextOptions,
    OutboundRecord,
    WebhookCapture,
} from "../stubs/evolution";
import type { E2eOrgMembership, E2eUser, MintExtra } from "../stubs/identity";
import type { LlmRecord } from "../stubs/llm";
import type { TranscriptionRecord } from "../stubs/transcription";
import {
    installDirectoryRoutes,
    type DirectoryInvitationSeed,
    type DirectoryMemberSeed,
} from "../stubs/directory";
import {
    installPushStub,
    type PushDeliveryRecord,
    type PushStubOptions,
} from "../stubs/push";
import {
    bridgePost,
    e2eOutDir,
    readRunJson,
    type RunIdentity,
    type RunLlm,
    type RunPush,
    type RunSink,
} from "./bridge";
import { t } from "./i18n";

export { expect };

export function uniquePart(): string {
    return randomUUID().slice(0, 8);
}

export const E2E_ROLES = ["viewer", "operator", "manager", "admin", "owner"] as const;

export type E2eRole = (typeof E2E_ROLES)[number];

const ROLE_NAMES: Record<E2eRole, string> = {
    viewer: "E2E Viewer",
    operator: "E2E Operator",
    manager: "E2E Manager",
    admin: "E2E Admin",
    owner: "E2E Owner",
};

export function userForRole(role: E2eRole, tenant: string, overrides?: Partial<E2eUser>): E2eUser {
    return {
        sub: overrides?.sub ?? `usr_e2e_${role}`,
        name: overrides?.name ?? ROLE_NAMES[role],
        email: overrides?.email ?? `${role}@e2e.invalid`,
        roles: overrides?.roles ?? [role],
        tenant: overrides?.tenant ?? tenant,
    };
}

export interface E2eHarness {
    baseUrl: string;
    globalToken: string;
    dataDir: string;
    logFile: string;
    binary: string;
}

export interface E2eOrg {
    id: string;
    name: string;
    slug: string;
    tenant: string;
    token: string;
    api: ApiClient;
}

export interface TranscriptionClient {
    url: string;
    model: string;
    keyEnv: string;
    requests(): Promise<TranscriptionRecord[]>;
    reset(): Promise<void>;
}

export interface LlmClient {
    url: string;
    model: string;
    keyEnv: string;
    requests(): Promise<LlmRecord[]>;
    reset(): Promise<void>;
}

export type SinkClient = Omit<EvolutionSink, "stop">;

export interface PushSinkClient {
    url: string;
    reset(endpoint?: string): Promise<void>;
    records(endpoint?: string): Promise<PushDeliveryRecord[]>;
    counts(): Promise<Record<string, number>>;
    count(endpoint: string): Promise<number>;
}

export interface LoginOptions {
    baseUrl?: string;
    org?: E2eOrg;
    directoryMembers?: DirectoryMemberSeed[];
    directoryInvitations?: DirectoryInvitationSeed[];
    pushEndpoint?: string;
    pushPermission?: PushStubOptions["permission"];
    push?: Omit<PushStubOptions, "endpoint" | "permission">;
    contextOptions?: BrowserContextOptions;
}

export interface IdentityClient {
    issuer: string;
    audience: string;
    jwksFile: string;
    mint(user: E2eUser, extra?: MintExtra): Promise<string>;
    expire(context: BrowserContext): void;
}

export interface ConsolePrefs {
    theme?: "dark" | "light";
    locale?: "en-US" | "pt-BR";
    mode?: "essential" | "advanced";
    rail?: "expanded" | "collapsed";
}

export interface IsolatedHarnessOptions {
    modelsDir?: string | null;
    assistant?: boolean;
    plugins?: boolean;
    popAuth?: boolean;
    firstRun?: boolean;
}

export type IsolatedHarness = Harness & {
    api: ApiClient;
    llm: { url: string; model: string; key: string };
};

export interface E2eFixtures {
    harness: E2eHarness;
    api: ApiClient;
    llm: LlmClient;
    transcription: TranscriptionClient;
    sink: SinkClient;
    pushSink: PushSinkClient;
    identity: IdentityClient;
    org: E2eOrg;
    loginAs(role: E2eRole, user?: Partial<E2eUser>, options?: LoginOptions): Promise<BrowserContext>;
    tokenLogin(page: Page, token: string): Promise<void>;
    isolatedHarness(options?: IsolatedHarnessOptions): Promise<IsolatedHarness>;
    prefs(context: BrowserContext, value: ConsolePrefs): Promise<void>;
}

interface BootRun {
    baseUrl: string;
    globalToken: string;
    dataDir: string;
    logFile: string;
    binary: string;
    outDir: string;
    bridgeUrl: string;
    llm: RunLlm;
    sink: RunSink;
    identity: RunIdentity;
    push: RunPush;
    transcription?: { url: string; model: string; keyEnv: string };
}

function bootRun(): BootRun {
    const run = readRunJson(e2eOutDir());
    return {
        baseUrl: run.baseUrl as string,
        globalToken: run.globalToken as string,
        dataDir: run.dataDir ?? "",
        logFile: run.logFile ?? "",
        binary: run.binary as string,
        outDir: run.outDir,
        bridgeUrl: run.bridgeUrl as string,
        llm: run.llm as RunLlm,
        sink: run.sink as RunSink,
        identity: run.identity as RunIdentity,
        push: run.push as RunPush,
        transcription: run.transcription,
    };
}

async function mintViaBridge(bridgeUrl: string, user: E2eUser, extra?: MintExtra): Promise<string> {
    const result = (await bridgePost(bridgeUrl, "/__e2e/bridge/mint", { user, extra: extra ?? {} })) as {
        token?: unknown;
    };
    if (typeof result.token !== "string" || result.token === "") {
        throw new Error("identity bridge answered without a token");
    }
    return result.token;
}

function llmClient(run: BootRun): LlmClient {
    const info = run.llm;
    return {
        url: info.url,
        model: info.model,
        keyEnv: info.keyEnv,
        requests: async () => {
            if (info.external) {
                return [];
            }
            const response = await fetch(new URL("/__e2e/llm/requests", info.url), {
                signal: AbortSignal.timeout(30_000),
            });
            if (!response.ok) {
                throw new Error(`llm requests answered HTTP ${response.status}`);
            }
            return (await response.json()) as LlmRecord[];
        },
        reset: async () => {
            if (info.external) {
                return;
            }
            const response = await fetch(new URL("/__e2e/llm/reset", info.url), {
                method: "POST",
                signal: AbortSignal.timeout(30_000),
            });
            if (!response.ok) {
                throw new Error(`llm reset answered HTTP ${response.status}`);
            }
        },
    };
}

function transcriptionClient(run: BootRun): TranscriptionClient {
    const info = run.transcription;
    if (info === undefined) {
        return {
            url: "",
            model: "",
            keyEnv: "",
            requests: async () => [],
            reset: async () => undefined,
        };
    }
    return {
        url: info.url,
        model: info.model,
        keyEnv: info.keyEnv,
        requests: async () => {
            const response = await fetch(new URL("/__e2e/transcription/requests", info.url), {
                signal: AbortSignal.timeout(30_000),
            });
            if (!response.ok) {
                throw new Error(`transcription requests answered HTTP ${response.status}`);
            }
            return (await response.json()) as TranscriptionRecord[];
        },
        reset: async () => {
            const response = await fetch(new URL("/__e2e/transcription/reset", info.url), {
                method: "POST",
                signal: AbortSignal.timeout(30_000),
            });
            if (!response.ok) {
                throw new Error(`transcription reset answered HTTP ${response.status}`);
            }
        },
    };
}

function pushSinkClient(run: BootRun): PushSinkClient {
    const base = run.push.url.replace(/\/+$/, "");
    const query = (endpoint: string | undefined): string =>
        endpoint === undefined || endpoint.trim() === ""
            ? ""
            : `?endpoint=${encodeURIComponent(endpoint.trim())}`;
    return {
        url: base,
        reset: async (endpoint) => {
            const init: RequestInit = {
                method: "POST",
                headers: { "content-type": "application/json" },
                body: JSON.stringify(endpoint === undefined ? {} : { endpoint }),
                signal: AbortSignal.timeout(15_000),
            };
            const response = await fetch(`${base}/__e2e/push/reset`, init);
            if (!response.ok) {
                throw new Error(`push sink reset answered HTTP ${response.status}`);
            }
        },
        records: async (endpoint) => {
            const response = await fetch(`${base}/__e2e/push/records${query(endpoint)}`, {
                signal: AbortSignal.timeout(15_000),
            });
            if (!response.ok) {
                throw new Error(`push sink records answered HTTP ${response.status}`);
            }
            const body = (await response.json()) as { records?: PushDeliveryRecord[] };
            return Array.isArray(body.records) ? body.records : [];
        },
        counts: async () => {
            const response = await fetch(`${base}/__e2e/push/counts`, {
                signal: AbortSignal.timeout(15_000),
            });
            if (!response.ok) {
                throw new Error(`push sink counts answered HTTP ${response.status}`);
            }
            const body = (await response.json()) as { counts?: Record<string, number> };
            return body.counts ?? {};
        },
        count: async (endpoint) => {
            const response = await fetch(`${base}/__e2e/push/records${query(endpoint)}`, {
                signal: AbortSignal.timeout(15_000),
            });
            if (!response.ok) {
                throw new Error(`push sink count answered HTTP ${response.status}`);
            }
            const body = (await response.json()) as { records?: PushDeliveryRecord[] };
            return Array.isArray(body.records) ? body.records.length : 0;
        },
    };
}

function mediaPayload(options: InboundMediaOptions): Record<string, unknown> {
    const { bytes, ...rest } = options;
    const payload: Record<string, unknown> = { ...rest };
    if (bytes !== undefined) {
        payload.base64 = Buffer.from(bytes).toString("base64");
    }
    return payload;
}

function sinkClient(run: BootRun): SinkClient {
    const bridgeUrl = run.bridgeUrl;
    return {
        url: run.sink.url,
        apiKey: run.sink.apiKey,
        open: async (instance) => {
            await bridgePost(bridgeUrl, "/__e2e/bridge/sink/open", { instance });
        },
        webhook: async (instance) => {
            return (await bridgePost(bridgeUrl, "/__e2e/bridge/sink/webhook", {
                instance,
            })) as WebhookCapture;
        },
        connectionUpdate: async (instance, state) => {
            await bridgePost(bridgeUrl, "/__e2e/bridge/sink/connection", { instance, state });
        },
        setOwnerNumber: async (instance, number) => {
            await bridgePost(bridgeUrl, "/__e2e/bridge/sink/owner", { instance, number });
        },
        setProfilePicture: async (contact, url) => {
            await bridgePost(bridgeUrl, "/__e2e/bridge/sink/profile-picture", { contact, url });
        },
        setUnknownNumbers: async (instance, numbers) => {
            await bridgePost(bridgeUrl, "/__e2e/bridge/sink/unknown-numbers", {
                instance,
                numbers,
            });
        },
        failNumberCheck: async (instance, rule) => {
            await bridgePost(bridgeUrl, "/__e2e/bridge/sink/fail-check", { instance, rule });
        },
        clearNumberCheckFailures: async (instance) => {
            await bridgePost(bridgeUrl, "/__e2e/bridge/sink/clear-check-failures", { instance });
        },
        setContacts: async (instance, contacts) => {
            await bridgePost(bridgeUrl, "/__e2e/bridge/sink/contacts", { instance, contacts });
        },
        contactsUpsert: async (instance, contacts) => {
            await bridgePost(bridgeUrl, "/__e2e/bridge/sink/contacts-upsert", { instance, contacts });
        },
        outbound: async (instance) => {
            return (await bridgePost(bridgeUrl, "/__e2e/bridge/sink/outbound", {
                instance,
            })) as OutboundRecord[];
        },
        rejected: async (instance) => {
            return (await bridgePost(bridgeUrl, "/__e2e/bridge/sink/rejected", {
                instance,
            })) as OutboundRecord[];
        },
        failSend: async (instance, rule) => {
            await bridgePost(bridgeUrl, "/__e2e/bridge/sink/fail-send", { instance, rule });
        },
        clearFailures: async (instance) => {
            await bridgePost(bridgeUrl, "/__e2e/bridge/sink/clear-failures", { instance });
        },
        inbound: {
            text: async (instance, options: InboundTextOptions) => {
                await bridgePost(bridgeUrl, "/__e2e/bridge/sink/inbound/text", { instance, options });
            },
            image: async (instance, options: InboundMediaOptions = {}) => {
                await bridgePost(bridgeUrl, "/__e2e/bridge/sink/inbound/image", {
                    instance,
                    options: mediaPayload(options),
                });
            },
            document: async (instance, options: InboundMediaOptions = {}) => {
                await bridgePost(bridgeUrl, "/__e2e/bridge/sink/inbound/document", {
                    instance,
                    options: mediaPayload(options),
                });
            },
            audio: async (instance, options: InboundMediaOptions = {}) => {
                await bridgePost(bridgeUrl, "/__e2e/bridge/sink/inbound/audio", {
                    instance,
                    options: mediaPayload(options),
                });
            },
            video: async (instance, options: InboundMediaOptions = {}) => {
                await bridgePost(bridgeUrl, "/__e2e/bridge/sink/inbound/video", {
                    instance,
                    options: mediaPayload(options),
                });
            },
            sticker: async (instance, options: InboundMediaOptions = {}) => {
                await bridgePost(bridgeUrl, "/__e2e/bridge/sink/inbound/sticker", {
                    instance,
                    options: mediaPayload(options),
                });
            },
            reaction: async (instance, options: InboundReactionOptions) => {
                await bridgePost(bridgeUrl, "/__e2e/bridge/sink/inbound/reaction", { instance, options });
            },
        },
    };
}

const orgCache = new Map<string, Promise<E2eOrg>>();
const contextExpirers = new WeakMap<BrowserContext, () => void>();

function fileSlugOf(file: string): string {
    const base = basename(file).replace(/\.spec\.ts$/, "");
    const slug = base
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, "-")
        .replace(/^-+|-+$/g, "")
        .slice(0, 40);
    return slug === "" ? "spec" : slug;
}

export const test = base.extend<E2eFixtures>({
    harness: async ({}, use) => {
        const run = bootRun();
        await use({
            baseUrl: run.baseUrl,
            globalToken: run.globalToken,
            dataDir: run.dataDir,
            logFile: run.logFile,
            binary: run.binary,
        });
    },
    api: async ({ harness }, use) => {
        await use(new ApiClient(harness.baseUrl));
    },
    llm: async ({}, use) => {
        await use(llmClient(bootRun()));
    },
    transcription: async ({}, use) => {
        await use(transcriptionClient(bootRun()));
    },
    sink: async ({}, use) => {
        await use(sinkClient(bootRun()));
    },
    pushSink: async ({}, use) => {
        await use(pushSinkClient(bootRun()));
    },
    identity: async ({}, use) => {
        const run = bootRun();
        const client: IdentityClient = {
            issuer: run.identity.issuer,
            audience: run.identity.audience,
            jwksFile: run.identity.jwksFile,
            mint: async (user, extra) => mintViaBridge(run.bridgeUrl, user, extra),
            expire: (context) => {
                contextExpirers.get(context)?.();
            },
        };
        await use(client);
    },
    org: async ({ harness }, use, testInfo) => {
        const key = `${testInfo.file}::${testInfo.workerIndex}`;
        let pending = orgCache.get(key);
        if (pending === undefined) {
            pending = (async () => {
                const api = new ApiClient(harness.baseUrl);
                const fileSlug = fileSlugOf(testInfo.file);
                const suffix = uniquePart();
                const unique = `e2e-${fileSlug}-w${testInfo.workerIndex}-${suffix}`;
                const name = `E2E ${fileSlug} org ${suffix}`;
                const created = await createOrg(api, harness.globalToken, {
                    name,
                    slug: unique,
                    externalTenantId: unique,
                });
                return {
                    id: created.id,
                    name: created.name ?? name,
                    slug: created.slug ?? unique,
                    tenant: created.external_tenant_id ?? unique,
                    token: harness.globalToken,
                    api: new ApiClient(harness.baseUrl),
                } satisfies E2eOrg;
            })();
            orgCache.set(key, pending);
        }
        await use(await pending);
    },
    loginAs: async ({ browser, org, api }, use) => {
        const run = bootRun();
        const contexts: BrowserContext[] = [];
        const loginAs = async (
            role: E2eRole,
            overrides?: Partial<E2eUser>,
            options: LoginOptions = {},
        ): Promise<BrowserContext> => {
            const targetOrg = options.org ?? org;
            const targetBaseUrl = options.baseUrl ?? run.baseUrl;
            const targetApi =
                options.org !== undefined || options.baseUrl !== undefined ? new ApiClient(targetBaseUrl) : api;
            const user = userForRole(role, targetOrg.tenant, overrides);
            const memberships: E2eOrgMembership[] = [
                {
                    tenant: targetOrg.tenant,
                    name: targetOrg.name,
                    roles: user.roles.length > 0 ? [...user.roles] : [role],
                },
            ];
            const state = { expired: false, activeTenant: targetOrg.tenant };
            const rolesFor = (tenant: string): string[] => {
                const found = memberships.find((item) => item.tenant === tenant);
                return found ? [...found.roles] : [role];
            };
            const mintFor = async (tenant: string): Promise<string> =>
                mintViaBridge(run.bridgeUrl, user, { org_id: tenant, roles: rolesFor(tenant) });
            const humanAuth = async () => ({
                access_token: await mintFor(state.activeTenant),
                token_type: "Bearer",
                expires_in: 3600,
                user: {
                    id: user.sub,
                    email: user.email,
                    display_name: user.name,
                    organizations: memberships.map((item) => ({
                        org_id: item.tenant,
                        name: item.name,
                        roles: [...item.roles],
                    })),
                },
            });
            const context = await browser.newContext(options.contextOptions);
            contexts.push(context);
            contextExpirers.set(context, () => {
                state.expired = true;
            });
            await context.route(/\/v1\/auth\/refresh(?:\?.*)?$/, async (route) => {
                if (state.expired) {
                    await route.fulfill({
                        status: 401,
                        contentType: "application/json",
                        body: JSON.stringify({ code: "session_expired", message: "session expired" }),
                    });
                    return;
                }
                await route.fulfill({
                    status: 200,
                    contentType: "application/json",
                    body: JSON.stringify(await humanAuth()),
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
                await route.fulfill({
                    status: 200,
                    contentType: "application/json",
                    body: JSON.stringify({
                        access_token: await mintFor(state.activeTenant),
                        token_type: "Bearer",
                        expires_in: 3600,
                    }),
                });
            });
            await context.route(/\/v1\/auth\/reauthenticate(?:\?.*)?$/, async (route) => {
                const now = Math.floor(Date.now() / 1000);
                const token = await mintViaBridge(run.bridgeUrl, user, {
                    org_id: state.activeTenant,
                    roles: rolesFor(state.activeTenant),
                    auth_time: now,
                });
                await route.fulfill({
                    status: 200,
                    contentType: "application/json",
                    body: JSON.stringify({
                        reauth_token: token,
                        auth_time: new Date(now * 1000).toISOString(),
                        expires_at: new Date((now + 3600) * 1000).toISOString(),
                        user: { id: user.sub, display_name: user.name, email: user.email },
                        organizations: memberships.map((item) => ({
                            id: item.tenant,
                            name: item.name,
                            roles: [...item.roles],
                        })),
                    }),
                });
            });
            await installDirectoryRoutes(context, {
                organizationId: targetOrg.id,
                signedIn: {
                    sub: user.sub,
                    name: user.name,
                    email: user.email,
                    roles: rolesFor(targetOrg.tenant),
                },
                members: options.directoryMembers,
                invitations: options.directoryInvitations,
            });
            if (options.pushEndpoint !== undefined) {
                await installPushStub(context, {
                    ...(options.push ?? {}),
                    endpoint: options.pushEndpoint,
                    permission: options.pushPermission,
                });
            }
            const warmToken = await mintFor(state.activeTenant);
            await targetApi.request("GET", `/admin/v1/orgs/${targetOrg.id}/members`, warmToken);
            return context;
        };
        await use(loginAs);
        for (const context of contexts) {
            await context.close().catch(() => undefined);
        }
    },
    tokenLogin: async ({ harness }, use) => {
        const tokenLogin = async (page: Page, token: string): Promise<void> => {
            await page.goto(`${harness.baseUrl}/login/token`);
            await page.getByLabel(t("login.tokenInstallLabel")).fill(token);
            await page.getByRole("button", { name: t("login.tokenSubmit") }).click();
            await expect(page.getByRole("heading", { name: t("login.tokenScreenTitle") })).toBeHidden({
                timeout: 30_000,
            });
            await expect.poll(() => page.url(), { timeout: 30_000 }).toMatch(/\/orgs(\/|$)/);
        };
        await use(tokenLogin);
    },
    isolatedHarness: async ({}, use) => {
        const run = bootRun();
        const started: Harness[] = [];
        const isolatedHarness = async (options: IsolatedHarnessOptions = {}): Promise<IsolatedHarness> => {
            const instance = await startHarness({
                binary: run.binary,
                llmUrl: run.llm.url,
                llmModel: run.llm.model,
                evolutionUrl: run.sink.proxyUrl,
                jwksFile: run.identity.jwksFile,
                issuer: run.identity.issuer,
                audience: run.identity.audience,
                modelsDir: options.modelsDir === undefined ? null : options.modelsDir,
                assistant: options.assistant ?? true,
                plugins: options.plugins ?? false,
                outDir: run.outDir,
                popAuth: options.popAuth === true,
                firstRun: options.firstRun === true,
            });
            started.push(instance);
            return {
                ...instance,
                api: new ApiClient(instance.baseUrl),
                llm: {
                    url: run.llm.url,
                    model: run.llm.model,
                    key: process.env[run.llm.keyEnv] ?? "e2e-stub-key",
                },
            };
        };
        await use(isolatedHarness);
        for (const instance of started) {
            await instance.stop().catch(() => undefined);
        }
    },
    prefs: async ({}, use) => {
        const prefs = async (context: BrowserContext, value: ConsolePrefs): Promise<void> => {
            const entries: Record<string, string> = {};
            if (value.theme !== undefined) {
                entries["poph-console.theme"] = value.theme;
            }
            if (value.locale !== undefined) {
                entries["poph-console.locale"] = value.locale;
            }
            if (value.mode !== undefined) {
                entries["poph-console.mode"] = value.mode;
            }
            if (value.rail !== undefined) {
                entries["poph-console.rail"] = value.rail;
            }
            await context.addInitScript((items: Record<string, string>) => {
                for (const [key, entry] of Object.entries(items)) {
                    localStorage.setItem(key, entry);
                }
            }, entries);
        };
        await use(prefs);
    },
});
