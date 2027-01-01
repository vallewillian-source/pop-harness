import { randomUUID } from "node:crypto";
import { formatPhone } from "../../src/i18n/format";
import { enabledToolsBody } from "../fixtures/agents";
import { bridgePost } from "../fixtures/bridge";
import type { E2eUser, MintExtra } from "../stubs/identity";
import { ApiError, type ApiClient } from "./api";
import {
    createAgent,
    createDepartment,
    createIntegration,
    createOrg,
    setDepartmentMembers,
} from "./seed";

export type OrgKey = "x" | "y";
export type ActorKey = "m" | "a" | "b" | "c" | "z";
export type LineKey = "w1" | "w2" | "w3";
export type DepartmentKey = "d1" | "d2";

export interface ReactivityOrg {
    key: OrgKey;
    id: string;
    name: string;
    slug: string;
    tenant: string;
}

export interface ReactivityDepartment {
    key: DepartmentKey;
    id: string;
    name: string;
    orgId: string;
}

export interface ReactivityMembership {
    orgKey: OrgKey;
    orgId: string;
    tenant: string;
    orgName: string;
    roles: string[];
}

export interface ReactivityActorData {
    key: ActorKey;
    sub: string;
    actorId: string;
    name: string;
    email: string;
    role: "manager" | "operator";
    orgKey: OrgKey;
    orgId: string;
    tenant: string;
    user: E2eUser;
    memberships: ReactivityMembership[];
    tokens: Partial<Record<OrgKey, string>>;
    token: string;
}

export interface ReactivityLine {
    key: LineKey;
    integrationId: string;
    instance: string;
    number: string;
    numberFormatted: string;
    agentId: string | null;
    agentName: string | null;
    departmentId: string | null;
    departmentKey: DepartmentKey | null;
    ownerActorId: string | null;
    ownerKey: ActorKey | null;
    hasAssistant: boolean;
}

export interface ReactivityContact {
    key: string;
    index: number;
    name: string;
    phone: string;
    phoneFormatted: string;
    jid: string;
}

export type ActorRef = ActorKey | ReactivityActorData;
export type LineRef = LineKey | ReactivityLine;
export type DepartmentRef = DepartmentKey | ReactivityDepartment | string;
export type ContactRef = ReactivityContact | string | number;

export type InboundMediaInput = {
    mimetype?: string;
    fileName?: string;
    caption?: string;
    base64?: string;
    bytes?: Uint8Array;
    url?: string;
    width?: number;
    height?: number;
};

export type InboundReactionInput = {
    emoji?: string;
    text?: string;
    targetId: string;
    targetFromMe?: boolean;
    senderTimestampMs?: number;
};

export type InboundPayload = {
    fromMe?: boolean;
    pushName?: string;
    id?: string;
    jid?: string;
    timestampSeconds?: number;
} & (
    | { text: string; image?: undefined; document?: undefined; reaction?: undefined }
    | { reaction: InboundReactionInput; text?: undefined; image?: undefined; document?: undefined }
    | { image: InboundMediaInput | true; text?: string; document?: undefined; reaction?: undefined }
    | { document: InboundMediaInput | true; text?: string; image?: undefined; reaction?: undefined }
);

export interface InboundResult {
    id: string;
    jid: string;
    line: LineKey;
    contact: string;
}

export interface ConversationRecord {
    id: string;
    org_id: string;
    status: string;
    assignee_id: string | null;
    target_department_id: string | null;
    version: number;
    [key: string]: unknown;
}

export interface MessageRecord {
    id: string;
    conversation_id: string;
    direction: string;
    origin: string;
    text: string | null;
    [key: string]: unknown;
}

export interface InternalConversationRecord {
    id: string;
    org_id: string;
    channel: string;
    type: string;
    title: string | null;
    participants: Array<Record<string, unknown>>;
    [key: string]: unknown;
}

export interface InternalMessageRecord {
    id: string;
    conversation_id: string;
    author_id: string | null;
    author_name: string | null;
    text: string;
    [key: string]: unknown;
}

export interface ConversationPageRecord {
    items: ConversationRecord[];
    next_cursor?: string | null;
    counts?: Record<string, number>;
}

export interface SeededConversation {
    contact: ReactivityContact;
    conversationId: string;
}

export interface ActionOptions {
    orgKey?: OrgKey;
}

export interface TransferOptions extends ActionOptions {
    reason?: string;
}

export interface CloseOptions extends ActionOptions {
    version?: number;
}

export interface ReplyOptions extends ActionOptions {
    clientMessageId?: string;
    authorName?: string;
}

export interface InternalCreateOptions extends ActionOptions {
    title?: string;
}

export interface SeedConversationsOptions {
    line?: LineRef;
    prefix?: string;
    delayMs?: number;
}

export interface ConversationQuery {
    limit?: number;
    status?: string;
    channel?: string;
    department?: string;
    assignee?: string;
    unassigned?: boolean;
    unread?: boolean;
    q?: string;
    queue?: boolean;
}

export interface ReactivityActions {
    assume(
        actor: ActorRef,
        conversationId: string,
        options?: ActionOptions,
    ): Promise<ConversationRecord>;
    handback(
        actor: ActorRef,
        conversationId: string,
        options?: ActionOptions,
    ): Promise<ConversationRecord>;
    assign(
        actor: ActorRef,
        conversationId: string,
        target: ActorRef | string | null,
        options?: ActionOptions,
    ): Promise<ConversationRecord>;
    transfer(
        actor: ActorRef,
        conversationId: string,
        department: DepartmentRef | null,
        options?: TransferOptions,
    ): Promise<ConversationRecord>;
    close(
        actor: ActorRef,
        conversationId: string,
        options?: CloseOptions,
    ): Promise<ConversationRecord>;
    reopen(
        actor: ActorRef,
        conversationId: string,
        options?: CloseOptions,
    ): Promise<ConversationRecord>;
    read(
        actor: ActorRef,
        conversationId: string,
        messageId?: string | null,
        options?: ActionOptions,
    ): Promise<Record<string, unknown>>;
    reply(
        actor: ActorRef,
        conversationId: string,
        text: string,
        options?: ReplyOptions,
    ): Promise<Record<string, unknown>>;
    react(
        actor: ActorRef,
        conversationId: string,
        messageId: string,
        emoji: string | null,
        options?: ActionOptions,
    ): Promise<Record<string, unknown>>;
    internalCreate(
        actor: ActorRef,
        participants: ActorRef[],
        options?: InternalCreateOptions,
    ): Promise<InternalConversationRecord>;
    internalPost(
        actor: ActorRef,
        conversationId: string,
        text: string,
        options?: ActionOptions,
    ): Promise<InternalMessageRecord>;
    internalAdd(
        actor: ActorRef,
        conversationId: string,
        participants: ActorRef[],
        options?: ActionOptions,
    ): Promise<InternalConversationRecord>;
    internalRemove(
        actor: ActorRef,
        conversationId: string,
        target: ActorRef,
        options?: ActionOptions,
    ): Promise<InternalConversationRecord>;
    internalLeave(
        actor: ActorRef,
        conversationId: string,
        options?: ActionOptions,
    ): Promise<Record<string, unknown>>;
    internalRead(
        actor: ActorRef,
        conversationId: string,
        messageId?: string | null,
        options?: ActionOptions,
    ): Promise<Record<string, unknown>>;
    internalList(
        actor: ActorRef,
        options?: ActionOptions,
    ): Promise<InternalConversationRecord[]>;
    internalMessages(
        actor: ActorRef,
        conversationId: string,
        options?: ActionOptions,
    ): Promise<InternalMessageRecord[]>;
    conversation(
        actor: ActorRef,
        conversationId: string,
        options?: ActionOptions,
    ): Promise<ConversationRecord>;
    conversations(
        actor: ActorRef,
        query?: ConversationQuery,
        options?: ActionOptions,
    ): Promise<ConversationPageRecord>;
    messages(
        actor: ActorRef,
        conversationId: string,
        options?: ActionOptions,
    ): Promise<MessageRecord[]>;
    latestMessage(
        actor: ActorRef,
        conversationId: string,
        options?: ActionOptions,
    ): Promise<MessageRecord | null>;
}

export interface ReactivityBoundActions {
    assume(conversationId: string, options?: ActionOptions): Promise<ConversationRecord>;
    handback(conversationId: string, options?: ActionOptions): Promise<ConversationRecord>;
    assign(
        conversationId: string,
        target: ActorRef | string | null,
        options?: ActionOptions,
    ): Promise<ConversationRecord>;
    transfer(
        conversationId: string,
        department: DepartmentRef | null,
        options?: TransferOptions,
    ): Promise<ConversationRecord>;
    close(conversationId: string, options?: CloseOptions): Promise<ConversationRecord>;
    reopen(conversationId: string, options?: CloseOptions): Promise<ConversationRecord>;
    read(
        conversationId: string,
        messageId?: string | null,
        options?: ActionOptions,
    ): Promise<Record<string, unknown>>;
    reply(
        conversationId: string,
        text: string,
        options?: ReplyOptions,
    ): Promise<Record<string, unknown>>;
    react(
        conversationId: string,
        messageId: string,
        emoji: string | null,
        options?: ActionOptions,
    ): Promise<Record<string, unknown>>;
    internalCreate(
        participants: ActorRef[],
        options?: InternalCreateOptions,
    ): Promise<InternalConversationRecord>;
    internalPost(
        conversationId: string,
        text: string,
        options?: ActionOptions,
    ): Promise<InternalMessageRecord>;
    internalAdd(
        conversationId: string,
        participants: ActorRef[],
        options?: ActionOptions,
    ): Promise<InternalConversationRecord>;
    internalRemove(
        conversationId: string,
        target: ActorRef,
        options?: ActionOptions,
    ): Promise<InternalConversationRecord>;
    internalLeave(
        conversationId: string,
        options?: ActionOptions,
    ): Promise<Record<string, unknown>>;
    internalRead(
        conversationId: string,
        messageId?: string | null,
        options?: ActionOptions,
    ): Promise<Record<string, unknown>>;
    internalList(options?: ActionOptions): Promise<InternalConversationRecord[]>;
    internalMessages(
        conversationId: string,
        options?: ActionOptions,
    ): Promise<InternalMessageRecord[]>;
    conversation(
        conversationId: string,
        options?: ActionOptions,
    ): Promise<ConversationRecord>;
    conversations(
        query?: ConversationQuery,
        options?: ActionOptions,
    ): Promise<ConversationPageRecord>;
    messages(conversationId: string, options?: ActionOptions): Promise<MessageRecord[]>;
    latestMessage(
        conversationId: string,
        options?: ActionOptions,
    ): Promise<MessageRecord | null>;
}

export interface ReactivitySeedDeps {
    baseUrl: string;
    globalToken: string;
    api: ApiClient;
    mint(user: E2eUser, extra?: MintExtra): Promise<string>;
    bridgeUrl: string;
    sinkUrl: string;
}

export interface ReactivitySeedOptions {
    suffix?: string;
    contactCount?: number;
    linkMatrix?: boolean;
}

export interface ReactivityWorld {
    suffix: string;
    baseUrl: string;
    bridgeUrl: string;
    sinkUrl: string;
    orgs: Record<OrgKey, ReactivityOrg>;
    departments: Record<DepartmentKey, ReactivityDepartment>;
    actors: Record<ActorKey, ReactivityActorData>;
    integrations: Record<LineKey, ReactivityLine>;
    contacts: ReactivityContact[];
    actions: ReactivityActions;
    contact(ref: ContactRef): ReactivityContact;
    addContact(name?: string): ReactivityContact;
    ensureContacts(count: number): ReactivityContact[];
    profilePictureUrl(name: string): string;
    inbound(line: LineRef, contact: ContactRef, input: InboundPayload): Promise<InboundResult>;
    connectionUpdate(line: LineRef, state: string): Promise<void>;
    setProfilePicture(contact: ContactRef, url: string | null): Promise<void>;
    seedConversations(
        count: number,
        options?: SeedConversationsOptions,
    ): Promise<SeededConversation[]>;
    findConversation(
        contact: ContactRef,
        options?: { line?: LineRef; orgKey?: OrgKey },
    ): Promise<ConversationRecord | null>;
    enableMatrix(orgKey?: OrgKey): Promise<void>;
    resolveActor(ref: ActorRef): ReactivityActorData;
    resolveLine(ref: LineRef): ReactivityLine;
    resolveDepartment(ref: DepartmentRef): ReactivityDepartment;
    tokenFor(actor: ActorRef, orgKey?: OrgKey): string;
    mintToken(actor: ActorRef, orgKey?: OrgKey): Promise<string>;
}

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

function recordOf(value: unknown): Record<string, unknown> {
    return isRecord(value) ? value : {};
}

function textOf(value: unknown, fallback = ""): string {
    return typeof value === "string" ? value : fallback;
}

function idOf(value: unknown): string {
    const record = recordOf(value);
    return textOf(record.id);
}

function sleep(ms: number): Promise<void> {
    return new Promise((resolve) => {
        setTimeout(resolve, ms);
    });
}

async function waitUntil<T>(
    label: string,
    check: () => Promise<T | null | undefined | false>,
    timeoutMs = 60_000,
    intervalMs = 100,
): Promise<T> {
    const deadline = Date.now() + timeoutMs;
    let last: unknown = null;
    while (Date.now() < deadline) {
        try {
            const value = await check();
            if (value !== null && value !== undefined && value !== false) {
                return value;
            }
            last = value;
        } catch (error) {
            last = error;
        }
        await sleep(intervalMs);
    }
    const detail = last instanceof Error ? last.message : String(last ?? "");
    throw new Error(`timed out waiting for ${label}${detail === "" ? "" : `: ${detail}`}`);
}

async function httpJson<T>(
    baseUrl: string,
    method: string,
    path: string,
    token: string,
    body?: unknown,
    headers?: Record<string, string>,
): Promise<T> {
    const requestHeaders: Record<string, string> = {
        accept: "application/json",
        authorization: `Bearer ${token}`,
        ...headers,
    };
    const init: RequestInit = {
        method,
        headers: requestHeaders,
        signal: AbortSignal.timeout(60_000),
    };
    if (body !== undefined) {
        requestHeaders["content-type"] = "application/json";
        init.body = JSON.stringify(body);
    }
    const response = await fetch(`${baseUrl.replace(/\/+$/, "")}${path}`, init);
    const text = await response.text();
    let parsed: unknown = null;
    if (text !== "") {
        try {
            parsed = JSON.parse(text) as unknown;
        } catch {
            parsed = { raw: text };
        }
    }
    if (!response.ok) {
        const errorBody = recordOf(parsed);
        const code = textOf(errorBody.code, `http_${response.status}`);
        const message = textOf(
            errorBody.message,
            `${method.toUpperCase()} ${path} answered HTTP ${response.status}`,
        );
        throw new ApiError(response.status, code, message, errorBody.details ?? null);
    }
    return parsed as T;
}

function contactPhone(index: number): string {
    return `55119${String(70000000 + index).padStart(8, "0")}`;
}

function mediaOptions(input: InboundMediaInput | true, text: string | undefined): Record<string, unknown> {
    const source: Record<string, unknown> = input === true ? {} : { ...input };
    if (source.bytes !== undefined) {
        source.base64 = Buffer.from(source.bytes as Uint8Array).toString("base64");
        delete source.bytes;
    }
    if (source.caption === undefined && text !== undefined) {
        source.caption = text;
    }
    return source;
}

export async function createReactivityWorld(
    deps: ReactivitySeedDeps,
    options: ReactivitySeedOptions = {},
): Promise<ReactivityWorld> {
    const suffix = options.suffix ?? randomUUID().slice(0, 8);
    const baseUrl = deps.baseUrl.replace(/\/+$/, "");
    const sinkUrl = deps.sinkUrl.replace(/\/+$/, "");
    const bridgeUrl = deps.bridgeUrl.replace(/\/+$/, "");

    const createOrgRecord = async (key: OrgKey, label: string): Promise<ReactivityOrg> => {
        const unique = `reactivity-${key}-${suffix}`;
        const created = await createOrg(deps.api, deps.globalToken, {
            name: `Reactivity ${label} ${suffix}`,
            slug: unique,
            externalTenantId: unique,
        });
        return {
            key,
            id: created.id,
            name: textOf(created.name, `Reactivity ${label} ${suffix}`),
            slug: textOf(created.slug, unique),
            tenant: textOf(created.external_tenant_id, unique),
        };
    };

    const orgX = await createOrgRecord("x", "X");
    const orgY = await createOrgRecord("y", "Y");
    const orgs: Record<OrgKey, ReactivityOrg> = { x: orgX, y: orgY };

    const createDepartmentRecord = async (
        key: DepartmentKey,
        org: ReactivityOrg,
    ): Promise<ReactivityDepartment> => {
        const name = `${key.toUpperCase()} ${suffix}`;
        const created = await createDepartment(deps.api, deps.globalToken, org.id, { name });
        return {
            key,
            id: idOf(created),
            name: textOf(created.name, name),
            orgId: org.id,
        };
    };

    const d1 = await createDepartmentRecord("d1", orgX);
    const d2 = await createDepartmentRecord("d2", orgX);
    const departments: Record<DepartmentKey, ReactivityDepartment> = { d1, d2 };

    const actorDefinitions: Array<{
        key: ActorKey;
        label: string;
        role: "manager" | "operator";
        orgKey: OrgKey;
        membershipKeys: OrgKey[];
    }> = [
        { key: "m", label: "M", role: "manager", orgKey: "x", membershipKeys: ["x"] },
        { key: "a", label: "A", role: "operator", orgKey: "x", membershipKeys: ["x"] },
        { key: "b", label: "B", role: "operator", orgKey: "x", membershipKeys: ["x"] },
        { key: "c", label: "C", role: "operator", orgKey: "x", membershipKeys: ["x"] },
        { key: "z", label: "Z", role: "operator", orgKey: "y", membershipKeys: ["y", "x"] },
    ];

    const actors = {} as Record<ActorKey, ReactivityActorData>;
    for (const definition of actorDefinitions) {
        const sub = `usr_rcv_${definition.key}_${suffix}`;
        const name = `${definition.label} ${definition.role === "manager" ? "Manager" : "Operator"} ${suffix}`;
        const email = `${definition.key}.${suffix}@reactivity.invalid`;
        const memberships: ReactivityMembership[] = definition.membershipKeys.map((orgKey) => {
            const org = orgs[orgKey];
            const roles = [
                orgKey === definition.orgKey ? definition.role : definition.role === "manager" ? "operator" : definition.role,
            ];
            return {
                orgKey,
                orgId: org.id,
                tenant: org.tenant,
                orgName: org.name,
                roles,
            };
        });
        const primary = memberships.find((membership) => membership.orgKey === definition.orgKey);
        if (primary === undefined) {
            throw new Error(`actor ${definition.key} has no primary organization`);
        }
        const user: E2eUser = {
            sub,
            name,
            email,
            roles: [...primary.roles],
            tenant: primary.tenant,
        };
        const tokens: Partial<Record<OrgKey, string>> = {};
        for (const membership of memberships) {
            tokens[membership.orgKey] = await deps.mint(user, {
                org_id: membership.tenant,
                roles: membership.roles,
            });
        }
        const token = tokens[definition.orgKey];
        if (token === undefined) {
            throw new Error(`actor ${definition.key} has no token for its primary organization`);
        }
        actors[definition.key] = {
            key: definition.key,
            sub,
            actorId: `user:${sub}`,
            name,
            email,
            role: definition.role,
            orgKey: definition.orgKey,
            orgId: primary.orgId,
            tenant: primary.tenant,
            user,
            memberships,
            tokens,
            token,
        };
    }

    await setDepartmentMembers(deps.api, deps.globalToken, orgX.id, d1.id, [
        actors.a.actorId,
        actors.b.actorId,
    ]);
    await setDepartmentMembers(deps.api, deps.globalToken, orgX.id, d2.id, [actors.c.actorId]);

    for (const actor of Object.values(actors)) {
        for (const membership of actor.memberships) {
            const token = actor.tokens[membership.orgKey];
            if (token === undefined) {
                continue;
            }
            await deps.api.request(
                "GET",
                `/admin/v1/orgs/${encodeURIComponent(membership.orgId)}/members?limit=200`,
                token,
            );
        }
    }

    const agentName = `G Assistant ${suffix}`;
    const agent = await createAgent(deps.api, deps.globalToken, orgX.id, {
        name: agentName,
        slug: `rcv-g-${suffix}`,
        departmentId: d1.id,
        handoffDepartmentId: d2.id,
    });
    await deps.api.request(
        "POST",
        `/admin/v1/orgs/${encodeURIComponent(orgX.id)}/agents/${encodeURIComponent(idOf(agent))}/instructions`,
        deps.globalToken,
        enabledToolsBody(agentName),
    );

    const pairAgentIntegration = async (
        instance: string,
        number: string,
        integrationId: string,
        version: number,
    ): Promise<void> => {
        await bridgePost(bridgeUrl, "/__e2e/bridge/sink/owner", { instance, number });
        await httpJson(
            baseUrl,
            "POST",
            `/admin/v1/orgs/${encodeURIComponent(orgX.id)}/agents/${encodeURIComponent(idOf(agent))}/integrations/${encodeURIComponent(integrationId)}/whatsapp/qrcode`,
            deps.globalToken,
            {},
            { "if-match": String(version) },
        );
        await bridgePost(bridgeUrl, "/__e2e/bridge/sink/open", { instance });
        await waitUntil("assistant channel connected", async () => {
            const state = await deps.api.request<{ connection_state?: string }>(
                "GET",
                `/admin/v1/orgs/${encodeURIComponent(orgX.id)}/agents/${encodeURIComponent(idOf(agent))}/integrations/${encodeURIComponent(integrationId)}/whatsapp/state`,
                deps.globalToken,
            );
            return state.connection_state === "connected" ? state : null;
        });
        await bridgePost(bridgeUrl, "/__e2e/bridge/sink/connection", {
            instance,
            state: "open",
        });
        await waitUntil("assistant channel number", async () => {
            const item = await deps.api.request<Record<string, unknown>>(
                "GET",
                `/admin/v1/orgs/${encodeURIComponent(orgX.id)}/agents/${encodeURIComponent(idOf(agent))}/integrations/${encodeURIComponent(integrationId)}`,
                deps.globalToken,
            );
            const configuration = recordOf(item.configuration);
            return configuration.phone === number ? item : null;
        }, 15_000);
    };

    const pairOrgIntegration = async (
        instance: string,
        number: string,
        integrationId: string,
        version: number,
    ): Promise<void> => {
        await bridgePost(bridgeUrl, "/__e2e/bridge/sink/owner", { instance, number });
        await httpJson(
            baseUrl,
            "POST",
            `/admin/v1/orgs/${encodeURIComponent(orgX.id)}/integrations/${encodeURIComponent(integrationId)}/whatsapp/qrcode`,
            deps.globalToken,
            {},
            { "if-match": String(version) },
        );
        await bridgePost(bridgeUrl, "/__e2e/bridge/sink/open", { instance });
        await waitUntil("organization channel connected", async () => {
            const state = await deps.api.request<{ connection_state?: string }>(
                "GET",
                `/admin/v1/orgs/${encodeURIComponent(orgX.id)}/integrations/${encodeURIComponent(integrationId)}/whatsapp/state`,
                deps.globalToken,
            );
            return state.connection_state === "connected" ? state : null;
        });
        await bridgePost(bridgeUrl, "/__e2e/bridge/sink/connection", {
            instance,
            state: "open",
        });
        await waitUntil("organization channel number", async () => {
            const item = await deps.api.request<Record<string, unknown>>(
                "GET",
                `/admin/v1/orgs/${encodeURIComponent(orgX.id)}/integrations/${encodeURIComponent(integrationId)}`,
                deps.globalToken,
            );
            const configuration = recordOf(item.configuration);
            return configuration.phone === number ? item : null;
        }, 15_000);
    };

    const w1Instance = `rcv-w1-${suffix}`;
    const w1Number = "5511999000001";
    const w1Integration = await createIntegration(
        deps.api,
        deps.globalToken,
        orgX.id,
        idOf(agent),
        {
            kind: "whatsapp",
            config: { evolution_instance_name: w1Instance },
        },
    );
    const w1Version = typeof w1Integration.version === "number" ? w1Integration.version : 1;
    await pairAgentIntegration(w1Instance, w1Number, idOf(w1Integration), w1Version);

    const w2Instance = `rcv-w2-${suffix}`;
    const w2Number = "5511999000002";
    const w2Created = await httpJson<Record<string, unknown>>(
        baseUrl,
        "POST",
        `/admin/v1/orgs/${encodeURIComponent(orgX.id)}/integrations`,
        deps.globalToken,
        {
            kind: "whatsapp",
            agent_id: null,
            config_json: {
                evolution_instance_name: w2Instance,
                department_id: d1.id,
            },
        },
    );
    const w2Version = typeof w2Created.version === "number" ? w2Created.version : 1;
    await pairOrgIntegration(w2Instance, w2Number, idOf(w2Created), w2Version);

    const w3Instance = `rcv-w3-${suffix}`;
    const w3Number = "5511999000003";
    const w3Created = await httpJson<Record<string, unknown>>(
        baseUrl,
        "POST",
        `/admin/v1/orgs/${encodeURIComponent(orgX.id)}/integrations`,
        deps.globalToken,
        {
            kind: "whatsapp",
            agent_id: null,
            owner_actor_id: actors.a.actorId,
            config_json: { evolution_instance_name: w3Instance },
        },
    );
    const w3Version = typeof w3Created.version === "number" ? w3Created.version : 1;
    await pairOrgIntegration(w3Instance, w3Number, idOf(w3Created), w3Version);

    const integrations: Record<LineKey, ReactivityLine> = {
        w1: {
            key: "w1",
            integrationId: idOf(w1Integration),
            instance: w1Instance,
            number: w1Number,
            numberFormatted: formatPhone(w1Number),
            agentId: idOf(agent),
            agentName,
            departmentId: d1.id,
            departmentKey: "d1",
            ownerActorId: null,
            ownerKey: null,
            hasAssistant: true,
        },
        w2: {
            key: "w2",
            integrationId: idOf(w2Created),
            instance: w2Instance,
            number: w2Number,
            numberFormatted: formatPhone(w2Number),
            agentId: null,
            agentName: null,
            departmentId: d1.id,
            departmentKey: "d1",
            ownerActorId: null,
            ownerKey: null,
            hasAssistant: false,
        },
        w3: {
            key: "w3",
            integrationId: idOf(w3Created),
            instance: w3Instance,
            number: w3Number,
            numberFormatted: formatPhone(w3Number),
            agentId: null,
            agentName: null,
            departmentId: null,
            departmentKey: null,
            ownerActorId: actors.a.actorId,
            ownerKey: "a",
            hasAssistant: false,
        },
    };

    const contacts: ReactivityContact[] = [];
    const makeContact = (index: number, name?: string): ReactivityContact => {
        const phone = contactPhone(index);
        return {
            key: `c${index}`,
            index,
            name: name ?? `Contact c${index}`,
            phone,
            phoneFormatted: formatPhone(phone),
            jid: `${phone}@s.whatsapp.net`,
        };
    };
    const initialContacts = options.contactCount ?? 12;
    for (let index = 1; index <= initialContacts; index += 1) {
        contacts.push(makeContact(index));
    }

    const resolveActor = (ref: ActorRef): ReactivityActorData => {
        if (typeof ref === "string") {
            const found = actors[ref as ActorKey];
            if (found === undefined) {
                throw new Error(`unknown actor: ${ref}`);
            }
            return found;
        }
        return ref;
    };

    const resolveLine = (ref: LineRef): ReactivityLine => {
        if (typeof ref === "string") {
            const found = integrations[ref as LineKey];
            if (found === undefined) {
                throw new Error(`unknown line: ${ref}`);
            }
            return found;
        }
        return ref;
    };

    const resolveDepartment = (ref: DepartmentRef): ReactivityDepartment => {
        if (typeof ref === "string") {
            if (ref === "d1" || ref === "d2") {
                return departments[ref];
            }
            const found = Object.values(departments).find(
                (department) => department.id === ref || department.name === ref,
            );
            if (found !== undefined) {
                return found;
            }
            throw new Error(`unknown department: ${ref}`);
        }
        return ref;
    };

    const departmentIdFor = (ref: DepartmentRef | null): string | null => {
        if (ref === null) {
            return null;
        }
        if (typeof ref === "string") {
            if (ref === "d1" || ref === "d2") {
                return departments[ref].id;
            }
            const found = Object.values(departments).find(
                (department) => department.id === ref || department.name === ref,
            );
            return found === undefined ? ref : found.id;
        }
        return ref.id;
    };

    const targetActorId = (target: ActorRef | string | null): string | null => {
        if (target === null) {
            return null;
        }
        if (typeof target === "string") {
            const known = actors[target as ActorKey];
            return known === undefined ? target : known.actorId;
        }
        return target.actorId;
    };

    const contactResolve = (ref: ContactRef): ReactivityContact => {
        if (typeof ref === "object") {
            return ref;
        }
        if (typeof ref === "number") {
            const found = contacts[ref - 1];
            if (found === undefined) {
                throw new Error(`contact index out of range: ${ref}`);
            }
            return found;
        }
        const found = contacts.find(
            (contact) => contact.key === ref || contact.jid === ref || contact.phone === ref,
        );
        if (found === undefined) {
            throw new Error(`unknown contact: ${ref}`);
        }
        return found;
    };

    const tokenFor = (actorRef: ActorRef, orgKey?: OrgKey): string => {
        const actor = resolveActor(actorRef);
        const key = orgKey ?? actor.orgKey;
        const token = actor.tokens[key];
        if (token === undefined) {
            throw new Error(`actor ${actor.key} has no token for organization ${key}`);
        }
        return token;
    };

    const mintToken = async (actorRef: ActorRef, orgKey?: OrgKey): Promise<string> => {
        const actor = resolveActor(actorRef);
        const key = orgKey ?? actor.orgKey;
        const membership = actor.memberships.find((item) => item.orgKey === key);
        if (membership === undefined) {
            throw new Error(`actor ${actor.key} is not a member of organization ${key}`);
        }
        return deps.mint(actor.user, { org_id: membership.tenant, roles: membership.roles });
    };

    const orgBase = (actorRef: ActorRef, orgKey?: OrgKey): { org: ReactivityOrg; token: string } => {
        const actor = resolveActor(actorRef);
        const key = orgKey ?? actor.orgKey;
        return { org: orgs[key], token: tokenFor(actor, key) };
    };

    const actionRequest = async <T>(
        actorRef: ActorRef,
        method: string,
        path: string,
        options?: ActionOptions,
        body?: unknown,
        headers?: Record<string, string>,
    ): Promise<T> => {
        const { org, token } = orgBase(actorRef, options?.orgKey);
        return httpJson<T>(
            baseUrl,
            method,
            `/admin/v1/orgs/${encodeURIComponent(org.id)}${path}`,
            token,
            body,
            headers,
        );
    };

    const conversationVersion = async (
        actorRef: ActorRef,
        conversationId: string,
        options?: ActionOptions,
    ): Promise<number> => {
        const detail = await actionRequest<ConversationRecord>(
            actorRef,
            "GET",
            `/conversations/${encodeURIComponent(conversationId)}`,
            options,
        );
        if (typeof detail.version !== "number") {
            throw new Error(`conversation ${conversationId} answered without a version`);
        }
        return detail.version;
    };

    const actions: ReactivityActions = {
        assume: async (actor, conversationId, options) =>
            actionRequest<ConversationRecord>(
                actor,
                "POST",
                `/conversations/${encodeURIComponent(conversationId)}/takeover`,
                options,
            ),
        handback: async (actor, conversationId, options) =>
            actionRequest<ConversationRecord>(
                actor,
                "POST",
                `/conversations/${encodeURIComponent(conversationId)}/handback`,
                options,
            ),
        assign: async (actor, conversationId, target, options) =>
            actionRequest<ConversationRecord>(
                actor,
                "POST",
                `/conversations/${encodeURIComponent(conversationId)}/assign`,
                options,
                { actor_id: targetActorId(target) },
            ),
        transfer: async (actor, conversationId, department, options) =>
            actionRequest<ConversationRecord>(
                actor,
                "POST",
                `/conversations/${encodeURIComponent(conversationId)}/transfer`,
                options,
                {
                    department_id: departmentIdFor(department),
                    reason: options?.reason ?? "Reactivity E2E transfer",
                },
            ),
        close: async (actor, conversationId, options) => {
            const version =
                options?.version ?? (await conversationVersion(actor, conversationId, options));
            return actionRequest<ConversationRecord>(
                actor,
                "POST",
                `/conversations/${encodeURIComponent(conversationId)}/close`,
                options,
                undefined,
                { "if-match": String(version) },
            );
        },
        reopen: async (actor, conversationId, options) => {
            const version =
                options?.version ?? (await conversationVersion(actor, conversationId, options));
            return actionRequest<ConversationRecord>(
                actor,
                "POST",
                `/conversations/${encodeURIComponent(conversationId)}/reopen`,
                options,
                undefined,
                { "if-match": String(version) },
            );
        },
        read: async (actor, conversationId, messageId, options) =>
            actionRequest<Record<string, unknown>>(
                actor,
                "POST",
                `/conversations/${encodeURIComponent(conversationId)}/read`,
                options,
                { last_read_message_id: messageId ?? null },
            ),
        reply: async (actor, conversationId, text, options) =>
            actionRequest<Record<string, unknown>>(
                actor,
                "POST",
                `/conversations/${encodeURIComponent(conversationId)}/messages`,
                options,
                {
                    text,
                    client_message_id: options?.clientMessageId ?? randomUUID(),
                    attachment_ids: [],
                    ...(options?.authorName === undefined
                        ? {}
                        : { author_name: options.authorName }),
                },
            ),
        react: async (actor, conversationId, messageId, emoji, options) => {
            const path = `/conversations/${encodeURIComponent(conversationId)}/messages/${encodeURIComponent(messageId)}/reaction`;
            if (emoji === null || emoji === "") {
                return actionRequest<Record<string, unknown>>(actor, "DELETE", path, options);
            }
            return actionRequest<Record<string, unknown>>(actor, "PUT", path, options, {
                emoji,
            });
        },
        internalCreate: async (actor, participants, options) =>
            actionRequest<InternalConversationRecord>(
                actor,
                "POST",
                "/internal-conversations",
                options,
                {
                    participant_ids: participants
                        .map((participant) => targetActorId(participant))
                        .filter((value): value is string => value !== null),
                    ...(options?.title === undefined ? {} : { title: options.title }),
                },
            ),
        internalPost: async (actor, conversationId, text, options) =>
            actionRequest<InternalMessageRecord>(
                actor,
                "POST",
                `/internal-conversations/${encodeURIComponent(conversationId)}/messages`,
                options,
                { text },
            ),
        internalAdd: async (actor, conversationId, participants, options) =>
            actionRequest<InternalConversationRecord>(
                actor,
                "POST",
                `/internal-conversations/${encodeURIComponent(conversationId)}/participants`,
                options,
                {
                    actor_ids: participants
                        .map((participant) => targetActorId(participant))
                        .filter((value): value is string => value !== null),
                },
            ),
        internalRemove: async (actor, conversationId, target, options) => {
            const actorId = targetActorId(target);
            if (actorId === null) {
                throw new Error("internalRemove needs a target actor");
            }
            return actionRequest<InternalConversationRecord>(
                actor,
                "DELETE",
                `/internal-conversations/${encodeURIComponent(conversationId)}/participants/${encodeURIComponent(actorId)}`,
                options,
            );
        },
        internalLeave: async (actor, conversationId, options) =>
            actionRequest<Record<string, unknown>>(
                actor,
                "POST",
                `/internal-conversations/${encodeURIComponent(conversationId)}/leave`,
                options,
            ),
        internalRead: async (actor, conversationId, messageId, options) =>
            actionRequest<Record<string, unknown>>(
                actor,
                "POST",
                `/internal-conversations/${encodeURIComponent(conversationId)}/read`,
                options,
                messageId === undefined || messageId === null
                    ? {}
                    : { last_read_message_id: messageId },
            ),
        internalList: async (actor, options) => {
            const page = await actionRequest<{ items?: InternalConversationRecord[] }>(
                actor,
                "GET",
                "/internal-conversations?limit=200",
                options,
            );
            return Array.isArray(page.items) ? page.items : [];
        },
        internalMessages: async (actor, conversationId, options) => {
            const page = await actionRequest<{ items?: InternalMessageRecord[] }>(
                actor,
                "GET",
                `/internal-conversations/${encodeURIComponent(conversationId)}/messages?limit=200`,
                options,
            );
            return Array.isArray(page.items) ? page.items : [];
        },
        conversation: async (actor, conversationId, options) =>
            actionRequest<ConversationRecord>(
                actor,
                "GET",
                `/conversations/${encodeURIComponent(conversationId)}`,
                options,
            ),
        conversations: async (actor, query = {}, options) => {
            const parameters = new URLSearchParams();
            parameters.set("limit", String(query.limit ?? 200));
            if (query.status !== undefined) parameters.set("status", query.status);
            if (query.channel !== undefined) parameters.set("channel", query.channel);
            if (query.department !== undefined) parameters.set("department", query.department);
            if (query.assignee !== undefined) parameters.set("assignee", query.assignee);
            if (query.unassigned !== undefined) {
                parameters.set("unassigned", String(query.unassigned));
            }
            if (query.unread !== undefined) parameters.set("unread", String(query.unread));
            if (query.q !== undefined) parameters.set("q", query.q);
            if (query.queue !== undefined) parameters.set("queue", String(query.queue));
            const page = await actionRequest<{
                items?: ConversationRecord[];
                next_cursor?: string | null;
                counts?: Record<string, number>;
            }>(
                actor,
                "GET",
                `/conversations?${parameters.toString()}`,
                options,
            );
            return {
                items: Array.isArray(page.items) ? page.items : [],
                next_cursor: page.next_cursor ?? null,
                ...(page.counts === undefined ? {} : { counts: page.counts }),
            };
        },
        messages: async (actor, conversationId, options) => {
            const page = await actionRequest<{ items?: MessageRecord[] }>(
                actor,
                "GET",
                `/conversations/${encodeURIComponent(conversationId)}/messages?limit=200`,
                options,
            );
            return Array.isArray(page.items) ? page.items : [];
        },
        latestMessage: async (actor, conversationId, options) => {
            const items = await actions.messages(actor, conversationId, options);
            return items.length === 0 ? null : (items[items.length - 1] ?? null);
        },
    };

    const enableMatrix = async (orgKey: OrgKey = "x"): Promise<void> => {
        const org = orgs[orgKey];
        const state = await httpJson<{ updated_at?: number }>(
            baseUrl,
            "GET",
            `/admin/v1/orgs/${encodeURIComponent(org.id)}/matrix`,
            deps.globalToken,
        );
        const version = typeof state.updated_at === "number" ? state.updated_at : 0;
        await httpJson(
            baseUrl,
            "PUT",
            `/admin/v1/orgs/${encodeURIComponent(org.id)}/matrix`,
            deps.globalToken,
            { enabled: true },
            { "if-match": String(version) },
        );
    };

    if (options.linkMatrix ?? true) {
        await enableMatrix("x");
    }

    let inboundCounter = 0;

    const inbound = async (
        lineRef: LineRef,
        contactRef: ContactRef,
        input: InboundPayload,
    ): Promise<InboundResult> => {
        const line = resolveLine(lineRef);
        const contact = contactResolve(contactRef);
        const id = input.id ?? `rcv-in-${suffix}-${++inboundCounter}`;
        const jid = input.jid ?? contact.jid;
        const pushName = input.pushName ?? (input.fromMe === true ? undefined : contact.name);
        const fromMe = input.fromMe ?? false;
        const timestampSeconds = input.timestampSeconds;
        const baseOptions: Record<string, unknown> = {
            id,
            jid,
            fromMe,
            pushName,
            timestampSeconds,
        };
        if (input.reaction !== undefined) {
            const reaction = input.reaction;
            await bridgePost(bridgeUrl, "/__e2e/bridge/sink/inbound/reaction", {
                instance: line.instance,
                options: {
                    ...baseOptions,
                    targetId: reaction.targetId,
                    targetFromMe: reaction.targetFromMe,
                    emoji: reaction.emoji ?? reaction.text ?? "",
                    senderTimestampMs: reaction.senderTimestampMs,
                },
            });
            return { id, jid, line: line.key, contact: contact.key };
        }
        if (input.image !== undefined) {
            await bridgePost(bridgeUrl, "/__e2e/bridge/sink/inbound/image", {
                instance: line.instance,
                options: { ...baseOptions, ...mediaOptions(input.image, input.text) },
            });
            return { id, jid, line: line.key, contact: contact.key };
        }
        if (input.document !== undefined) {
            await bridgePost(bridgeUrl, "/__e2e/bridge/sink/inbound/document", {
                instance: line.instance,
                options: { ...baseOptions, ...mediaOptions(input.document, input.text) },
            });
            return { id, jid, line: line.key, contact: contact.key };
        }
        if (input.text !== undefined) {
            await bridgePost(bridgeUrl, "/__e2e/bridge/sink/inbound/text", {
                instance: line.instance,
                options: { ...baseOptions, text: input.text },
            });
            return { id, jid, line: line.key, contact: contact.key };
        }
        throw new Error("inbound needs text, image, document or reaction");
    };

    const connectionUpdate = async (lineRef: LineRef, state: string): Promise<void> => {
        const line = resolveLine(lineRef);
        await bridgePost(bridgeUrl, "/__e2e/bridge/sink/connection", {
            instance: line.instance,
            state,
        });
    };

    const profilePictureUrl = (name: string): string =>
        `${sinkUrl}/__e2e/evolution/picture/${encodeURIComponent(name)}`;

    const setProfilePicture = async (
        contactRef: ContactRef,
        url: string | null,
    ): Promise<void> => {
        const contact = contactResolve(contactRef);
        const resolved =
            url === null
                ? null
                : url.startsWith("http://") || url.startsWith("https://")
                  ? url
                  : profilePictureUrl(url);
        await bridgePost(bridgeUrl, "/__e2e/bridge/sink/profile-picture", {
            contact: contact.jid,
            url: resolved,
        });
    };

    const contact = (ref: ContactRef): ReactivityContact => {
        if (typeof ref === "number") {
            return contacts[ref - 1] ?? addContact();
        }
        if (typeof ref === "string") {
            const found = contacts.find(
                (item) => item.key === ref || item.jid === ref || item.phone === ref,
            );
            if (found !== undefined) {
                return found;
            }
        }
        if (typeof ref === "object") {
            return ref;
        }
        throw new Error(`unknown contact: ${String(ref)}`);
    };

    const addContact = (name?: string): ReactivityContact => {
        const index = contacts.length + 1;
        const created = makeContact(index, name);
        contacts.push(created);
        return created;
    };

    const ensureContacts = (count: number): ReactivityContact[] => {
        while (contacts.length < count) {
            addContact();
        }
        return contacts.slice(0, count);
    };

    const findConversation = async (
        contactRef: ContactRef,
        findOptions: { line?: LineRef; orgKey?: OrgKey } = {},
    ): Promise<ConversationRecord | null> => {
        const resolvedContact = contactResolve(contactRef);
        const line = findOptions.line === undefined ? undefined : resolveLine(findOptions.line);
        const org = orgs[findOptions.orgKey ?? "x"];
        const tokens = [
            deps.globalToken,
            ...Object.values(actors).map((actor) => actor.token),
        ];
        for (const token of tokens) {
            const page = await httpJson<{ items?: ConversationRecord[] }>(
                baseUrl,
                "GET",
                `/admin/v1/orgs/${encodeURIComponent(org.id)}/conversations?limit=200`,
                token,
            );
            const items = Array.isArray(page.items) ? page.items : [];
            const found =
                items.find((item) => {
                    if (item.external_peer !== resolvedContact.phone) {
                        return false;
                    }
                    if (line === undefined) {
                        return true;
                    }
                    return item.integration_id === line.integrationId;
                }) ?? null;
            if (found !== null) {
                return found;
            }
        }
        return null;
    };

    const seedConversations = async (
        count: number,
        seedOptions: SeedConversationsOptions = {},
    ): Promise<SeededConversation[]> => {
        const targets = ensureContacts(count);
        const line = resolveLine(seedOptions.line ?? "w2");
        const prefix = seedOptions.prefix ?? "Seed conversation";
        const delayMs = seedOptions.delayMs ?? 5;
        for (let index = 0; index < targets.length; index += 1) {
            const target = targets[index];
            if (target === undefined) {
                continue;
            }
            await inbound(line, target, {
                text: `${prefix} ${index + 1} ${suffix}`,
                id: `rcv-seed-${suffix}-${index + 1}`,
            });
            if (delayMs > 0 && index + 1 < targets.length) {
                await sleep(delayMs);
            }
        }
        const wanted = new Map(targets.map((item) => [item.phone, item]));
        const found = new Map<string, string>();
        return waitUntil(
            "seeded conversations",
            async () => {
                const page = await deps.api.request<{ items?: Array<Record<string, unknown>> }>(
                    "GET",
                    `/admin/v1/orgs/${encodeURIComponent(orgX.id)}/conversations?limit=200`,
                    deps.globalToken,
                );
                const items = Array.isArray(page.items) ? page.items : [];
                for (const item of items) {
                    const peer = textOf(item.external_peer);
                    const integrationId = textOf(item.integration_id);
                    const conversationId = textOf(item.id);
                    if (
                        peer === "" ||
                        conversationId === "" ||
                        !wanted.has(peer) ||
                        found.has(peer)
                    ) {
                        continue;
                    }
                    if (integrationId !== "" && integrationId !== line.integrationId) {
                        continue;
                    }
                    found.set(peer, conversationId);
                }
                if (targets.length > 0 && targets.every((item) => found.has(item.phone))) {
                    return targets.map((item) => ({
                        contact: item,
                        conversationId: found.get(item.phone) ?? "",
                    }));
                }
                return null;
            },
            30_000,
            50,
        );
    };

    return {
        suffix,
        baseUrl,
        bridgeUrl,
        sinkUrl,
        orgs,
        departments,
        actors,
        integrations,
        contacts,
        actions,
        contact,
        addContact,
        ensureContacts,
        profilePictureUrl,
        inbound,
        connectionUpdate,
        setProfilePicture,
        seedConversations,
        findConversation,
        enableMatrix,
        resolveActor,
        resolveLine,
        resolveDepartment,
        tokenFor,
        mintToken,
    };
}
