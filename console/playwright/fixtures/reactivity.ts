import type { BrowserContext } from "@playwright/test";
import { e2eOutDir, readRunJson } from "./bridge";
import { expect, test as base, type IdentityClient } from "./index";
import {
    createReactivityWorld,
    type ActionOptions,
    type ActorKey,
    type ActorRef,
    type CloseOptions,
    type ConversationQuery,
    type DepartmentRef,
    type InternalCreateOptions,
    type OrgKey,
    type ReactivityActions,
    type ReactivityActorData,
    type ReactivityBoundActions,
    type ReactivityWorld,
    type ReplyOptions,
    type TransferOptions,
} from "../harness/reactivity-seed";
import { startSseRecorder, type SseRecorder, type SseRecorderOptions } from "../harness/sse-recorder";
import { ReactivityPage } from "../pages/reactivity";

export { expect };

const ACTOR_KEYS: readonly ActorKey[] = ["m", "a", "b", "c", "z"];

export interface ReactivityContextOptions {
    viewport?: { width: number; height: number };
    colorScheme?: "light" | "dark";
    locale?: string;
}

export interface ActorRecorderOptions {
    orgKey?: OrgKey;
    lastEventId?: number | null;
    after?: number | null;
    onEvent?: SseRecorderOptions["onEvent"];
}

export interface ReactivityActorSession extends ReactivityActorData {
    readonly context: BrowserContext;
    readonly page: import("@playwright/test").Page;
    readonly ui: ReactivityPage;
    readonly api: ReactivityBoundActions;
    newContext(options?: ReactivityContextOptions): Promise<ReactivityActorSession>;
    gotoInbox(orgKey?: OrgKey): Promise<void>;
    gotoConversation(conversationId: string, orgKey?: OrgKey): Promise<void>;
    gotoInternal(conversationId?: string, orgKey?: OrgKey): Promise<void>;
    gotoRoute(route: string, orgKey?: OrgKey): Promise<void>;
    createRecorder(options?: ActorRecorderOptions): Promise<SseRecorder>;
}

export type ReactivityActors = Record<ActorKey, ReactivityActorSession>;

export interface ReactivityFixtures {
    world: ReactivityWorld;
    actors: ReactivityActors;
    actions: ReactivityActions;
}

function bindActions(world: ReactivityWorld, actorKey: ActorKey): ReactivityBoundActions {
    const actor = world.actors[actorKey];
    return {
        assume: (conversationId: string, options?: ActionOptions) =>
            world.actions.assume(actor, conversationId, options),
        handback: (conversationId: string, options?: ActionOptions) =>
            world.actions.handback(actor, conversationId, options),
        assign: (
            conversationId: string,
            target: ActorRef | string | null,
            options?: ActionOptions,
        ) => world.actions.assign(actor, conversationId, target, options),
        transfer: (
            conversationId: string,
            department: DepartmentRef | null,
            options?: TransferOptions,
        ) => world.actions.transfer(actor, conversationId, department, options),
        close: (conversationId: string, options?: CloseOptions) =>
            world.actions.close(actor, conversationId, options),
        reopen: (conversationId: string, options?: CloseOptions) =>
            world.actions.reopen(actor, conversationId, options),
        read: (conversationId: string, messageId?: string | null, options?: ActionOptions) =>
            world.actions.read(actor, conversationId, messageId, options),
        reply: (conversationId: string, text: string, options?: ReplyOptions) =>
            world.actions.reply(actor, conversationId, text, options),
        react: (
            conversationId: string,
            messageId: string,
            emoji: string | null,
            options?: ActionOptions,
        ) => world.actions.react(actor, conversationId, messageId, emoji, options),
        internalCreate: (participants: ActorRef[], options?: InternalCreateOptions) =>
            world.actions.internalCreate(actor, participants, options),
        internalPost: (conversationId: string, text: string, options?: ActionOptions) =>
            world.actions.internalPost(actor, conversationId, text, options),
        internalAdd: (
            conversationId: string,
            participants: ActorRef[],
            options?: ActionOptions,
        ) => world.actions.internalAdd(actor, conversationId, participants, options),
        internalRemove: (conversationId: string, target: ActorRef, options?: ActionOptions) =>
            world.actions.internalRemove(actor, conversationId, target, options),
        internalLeave: (conversationId: string, options?: ActionOptions) =>
            world.actions.internalLeave(actor, conversationId, options),
        internalRead: (
            conversationId: string,
            messageId?: string | null,
            options?: ActionOptions,
        ) => world.actions.internalRead(actor, conversationId, messageId, options),
        internalList: (options?: ActionOptions) => world.actions.internalList(actor, options),
        internalMessages: (conversationId: string, options?: ActionOptions) =>
            world.actions.internalMessages(actor, conversationId, options),
        conversation: (conversationId: string, options?: ActionOptions) =>
            world.actions.conversation(actor, conversationId, options),
        conversations: (query?: ConversationQuery, options?: ActionOptions) =>
            world.actions.conversations(actor, query, options),
        messages: (conversationId: string, options?: ActionOptions) =>
            world.actions.messages(actor, conversationId, options),
        latestMessage: (conversationId: string, options?: ActionOptions) =>
            world.actions.latestMessage(actor, conversationId, options),
    };
}

interface AuthState {
    activeOrgKey: OrgKey;
    expired: boolean;
}

async function installAuthRoutes(
    context: BrowserContext,
    actor: ReactivityActorData,
    identity: IdentityClient,
    state: AuthState,
): Promise<void> {
    const membershipFor = (orgKey: OrgKey) => {
        const membership = actor.memberships.find((item) => item.orgKey === orgKey);
        if (membership === undefined) {
            throw new Error(`actor ${actor.key} is not a member of organization ${orgKey}`);
        }
        return membership;
    };
    const membershipFrom = (requested: string) =>
        actor.memberships.find(
            (item) => item.tenant === requested || item.orgKey === requested || item.orgId === requested,
        );
    const mintFor = async (orgKey: OrgKey): Promise<string> => {
        const membership = membershipFor(orgKey);
        return identity.mint(actor.user, {
            org_id: membership.tenant,
            roles: membership.roles,
        });
    };
    const humanAuth = async (orgKey: OrgKey) => ({
        access_token: await mintFor(orgKey),
        token_type: "Bearer",
        expires_in: 3600,
        user: {
            id: actor.sub,
            email: actor.email,
            display_name: actor.name,
            organizations: actor.memberships.map((item) => ({
                org_id: item.tenant,
                name: item.orgName,
                roles: [...item.roles],
            })),
        },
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
            body: JSON.stringify(await humanAuth(state.activeOrgKey)),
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
        const target = requested === "" ? undefined : membershipFrom(requested);
        if (target === undefined) {
            await route.fulfill({
                status: 403,
                contentType: "application/json",
                body: JSON.stringify({ code: "not_a_member", message: "not a member of the organization" }),
            });
            return;
        }
        state.activeOrgKey = target.orgKey;
        await route.fulfill({
            status: 200,
            contentType: "application/json",
            body: JSON.stringify({
                access_token: await mintFor(target.orgKey),
                token_type: "Bearer",
                expires_in: 3600,
            }),
        });
    });
    await context.route(/\/v1\/auth\/reauthenticate(?:\?.*)?$/, async (route) => {
        const now = Math.floor(Date.now() / 1000);
        const membership = membershipFor(state.activeOrgKey);
        const token = await identity.mint(actor.user, {
            org_id: membership.tenant,
            roles: membership.roles,
            auth_time: now,
        });
        await route.fulfill({
            status: 200,
            contentType: "application/json",
            body: JSON.stringify({
                reauth_token: token,
                auth_time: new Date(now * 1000).toISOString(),
                expires_at: new Date((now + 3600) * 1000).toISOString(),
                user: { id: actor.sub, display_name: actor.name, email: actor.email },
                organizations: actor.memberships.map((item) => ({
                    id: item.tenant,
                    name: item.orgName,
                    roles: [...item.roles],
                })),
            }),
        });
    });
}

export const test = base.extend<ReactivityFixtures>({
    world: async ({ harness, api, identity }, use, testInfo) => {
        const run = readRunJson(e2eOutDir());
        if (run.bridgeUrl === undefined || run.sink === undefined) {
            throw new Error("the e2e run record has no bridge or evolution sink");
        }
        const world = await createReactivityWorld(
            {
                baseUrl: harness.baseUrl,
                globalToken: harness.globalToken,
                api,
                mint: (user, extra) => identity.mint(user, extra),
                bridgeUrl: run.bridgeUrl,
                sinkUrl: run.sink.url,
            },
            { linkMatrix: testInfo.title.includes("@matrix-off") ? false : undefined },
        );
        await use(world);
    },
    actors: async ({ browser, world, identity }, use) => {
        const sessions: ReactivityActorSession[] = [];
        const recorders = new Map<ReactivityActorSession, SseRecorder[]>();
        const makeSession = async (
            actorKey: ActorKey,
            contextOptions: ReactivityContextOptions = {},
        ): Promise<ReactivityActorSession> => {
            const actor = world.actors[actorKey];
            const context = await browser.newContext({
                viewport: contextOptions.viewport ?? { width: 1440, height: 900 },
                colorScheme: contextOptions.colorScheme ?? "light",
                locale: contextOptions.locale ?? "en-US",
            });
            const authState: AuthState = { activeOrgKey: actor.orgKey, expired: false };
            await installAuthRoutes(context, actor, identity, authState);
            const page = await context.newPage();
            const sessionRecorders: SseRecorder[] = [];
            const orgIdFor = (orgKey?: OrgKey): string => world.orgs[orgKey ?? actor.orgKey].id;
            const session: ReactivityActorSession = {
                ...actor,
                context,
                page,
                ui: new ReactivityPage(page),
                api: bindActions(world, actorKey),
                newContext: (options?: ReactivityContextOptions) => makeSession(actorKey, options),
                gotoInbox: async (orgKey?: OrgKey) => {
                    await page.goto(
                        `${world.baseUrl}/orgs/${encodeURIComponent(orgIdFor(orgKey))}/inbox`,
                    );
                },
                gotoConversation: async (conversationId: string, orgKey?: OrgKey) => {
                    await page.goto(
                        `${world.baseUrl}/orgs/${encodeURIComponent(orgIdFor(orgKey))}/inbox/${encodeURIComponent(conversationId)}`,
                    );
                },
                gotoInternal: async (conversationId?: string, orgKey?: OrgKey) => {
                    const base = `${world.baseUrl}/orgs/${encodeURIComponent(orgIdFor(orgKey))}/inbox/internal`;
                    await page.goto(
                        conversationId === undefined
                            ? base
                            : `${base}/${encodeURIComponent(conversationId)}`,
                    );
                },
                gotoRoute: async (route: string, orgKey?: OrgKey) => {
                    const trimmed = route.replace(/^\/+/, "");
                    await page.goto(
                        `${world.baseUrl}/orgs/${encodeURIComponent(orgIdFor(orgKey))}/${trimmed}`,
                    );
                },
                createRecorder: async (options: ActorRecorderOptions = {}) => {
                    const orgKey = options.orgKey ?? actor.orgKey;
                    const recorder = await startSseRecorder({
                        baseUrl: world.baseUrl,
                        orgId: world.orgs[orgKey].id,
                        token: world.tokenFor(actor, orgKey),
                        ...(options.lastEventId !== undefined
                            ? { lastEventId: options.lastEventId }
                            : {}),
                        ...(options.after !== undefined ? { after: options.after } : {}),
                        ...(options.onEvent !== undefined ? { onEvent: options.onEvent } : {}),
                    });
                    sessionRecorders.push(recorder);
                    return recorder;
                },
            };
            recorders.set(session, sessionRecorders);
            sessions.push(session);
            return session;
        };
        const actors = {} as ReactivityActors;
        for (const key of ACTOR_KEYS) {
            actors[key] = await makeSession(key);
        }
        await use(actors);
        for (const session of [...sessions].reverse()) {
            const open = recorders.get(session) ?? [];
            for (const recorder of open) {
                await recorder.stop().catch(() => undefined);
            }
            await session.context.close().catch(() => undefined);
        }
    },
    actions: async ({ world }, use) => {
        await use(world.actions);
    },
});
