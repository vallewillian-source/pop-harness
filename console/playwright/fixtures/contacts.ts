import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { expect, type Page, type Route } from "@playwright/test";
import type { ApiClient } from "../harness/api";
import { ApiError } from "../harness/api";
import {
    createAgent,
    createDepartment,
    setDepartmentMembers,
    type JsonRecord,
} from "../harness/seed";
import type { SinkContact } from "../stubs/evolution";
import type { E2eHarness, E2eOrg, SinkClient } from "./index";
import { uniquePart } from "./index";
import { t } from "./i18n";
import { connectWhatsappViaApi } from "./whatsapp";

export interface ContactListItem {
    id: string;
    name: string;
    phone?: string | null;
    letter?: string;
}

export interface ContactListBody {
    items: ContactListItem[];
    total: number;
    letters?: Array<{ letter: string; count: number; offset: number }>;
    sync?: {
        state: string;
        total?: number;
        hidden?: number;
        error_code?: string | null;
    } | null;
}

export interface SeededChannel {
    agentId: string;
    integrationId: string;
    instance: string;
}

export function fictionalDigits(seed: number): string {
    const middle = String(1000000 + (seed % 9000000)).padStart(7, "0");
    return `5511${middle}`;
}

export function fictionalJid(digits: string): string {
    return `${digits}@s.whatsapp.net`;
}

export function snapshotContact(digits: string, profileName: string): SinkContact {
    return { remoteJid: fictionalJid(digits), pushName: profileName };
}

export async function seedCompanyChannel(
    api: ApiClient,
    harness: E2eHarness,
    sink: SinkClient,
    org: E2eOrg,
    memberActorIds: string[] = [],
): Promise<SeededChannel> {
    const suffix = uniquePart();
    const department = await createDepartment(api, org.token, org.id, {
        name: `Contacts Dept ${suffix}`,
    });
    if (memberActorIds.length > 0) {
        await setDepartmentMembers(api, org.token, org.id, department.id, memberActorIds);
    }
    const agent = await createAgent(api, org.token, org.id, {
        name: `Contacts Agent ${suffix}`,
        slug: `e2e-ctt-agent-${suffix}`,
        departmentId: department.id,
    });
    const { integration, instance } = await connectWhatsappViaApi(
        api,
        harness,
        sink,
        org.id,
        agent.id,
        `e2e-ctt17-${suffix}`,
    );
    return { agentId: agent.id, integrationId: integration.id, instance };
}

export async function setSinkContacts(
    sink: SinkClient,
    instance: string,
    contacts: SinkContact[],
): Promise<void> {
    if (sink.setContacts === undefined) {
        throw new Error("the evolution sink client has no contacts control");
    }
    await sink.setContacts(instance, contacts);
}

export async function upsertSinkContacts(
    sink: SinkClient,
    instance: string,
    contacts: SinkContact[],
): Promise<void> {
    if (sink.contactsUpsert === undefined) {
        throw new Error("the evolution sink client has no contacts upsert control");
    }
    await sink.contactsUpsert(instance, contacts);
}

export async function setSinkUnknownNumbers(
    sink: SinkClient,
    instance: string,
    numbers: string[],
): Promise<void> {
    if (sink.setUnknownNumbers === undefined) {
        throw new Error("the evolution sink client has no unknown numbers control");
    }
    await sink.setUnknownNumbers(instance, numbers);
}

function orgBase(orgId: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(orgId)}/contacts`;
}

export function contactsListPath(
    orgId: string,
    params: { integrationId?: string; q?: string; limit?: number } = {},
): string {
    const query = new URLSearchParams();
    if (params.integrationId !== undefined) {
        query.set("integration_id", params.integrationId);
    }
    if (params.q !== undefined && params.q !== "") {
        query.set("q", params.q);
    }
    if (params.limit !== undefined) {
        query.set("limit", String(params.limit));
    }
    const suffix = query.toString();
    return suffix === "" ? orgBase(orgId) : `${orgBase(orgId)}?${suffix}`;
}

export function contactPath(orgId: string, contactId: string): string {
    return `${orgBase(orgId)}/${encodeURIComponent(contactId)}`;
}

export function contactAvatarPath(orgId: string, contactId: string): string {
    return `${contactPath(orgId, contactId)}/avatar`;
}

export async function fetchContacts(
    api: ApiClient,
    token: string,
    orgId: string,
    params: { integrationId?: string; q?: string; limit?: number } = {},
): Promise<ContactListBody> {
    return api.request<ContactListBody>("GET", contactsListPath(orgId, params), token);
}

export async function requestStatus(
    api: ApiClient,
    method: string,
    path: string,
    token: string,
): Promise<number> {
    try {
        await api.request<unknown>(method, path, token);
        return 200;
    } catch (error) {
        if (error instanceof ApiError) {
            return error.status;
        }
        throw error;
    }
}

export async function requestSync(
    api: ApiClient,
    token: string,
    orgId: string,
    integrationId: string,
): Promise<void> {
    await api.request<unknown>("POST", `${orgBase(orgId)}/sync`, token, {
        integration_id: integrationId,
    });
}

export async function waitForChannelContact(
    api: ApiClient,
    org: E2eOrg,
    integrationId: string,
    digits: string,
): Promise<ContactListItem> {
    let found: ContactListItem | undefined;
    await expect
        .poll(
            async () => {
                try {
                    const body = await fetchContacts(api, org.token, org.id, {
                        integrationId,
                        limit: 200,
                    });
                    found = body.items.find(
                        (item) => (item.phone ?? "").replace(/\D/g, "") === digits,
                    );
                    return found?.id ?? "";
                } catch {
                    return "";
                }
            },
            { timeout: 90_000 },
        )
        .not.toBe("");
    if (found === undefined) {
        throw new Error(`channel contact ${digits} never appeared`);
    }
    return found;
}

export async function waitForOrgContact(
    api: ApiClient,
    org: E2eOrg,
    digits: string,
): Promise<ContactListItem> {
    let found: ContactListItem | undefined;
    await expect
        .poll(
            async () => {
                try {
                    const body = await fetchContacts(api, org.token, org.id, { limit: 200 });
                    found = body.items.find(
                        (item) => (item.phone ?? "").replace(/\D/g, "") === digits,
                    );
                    return found?.id ?? "";
                } catch {
                    return "";
                }
            },
            { timeout: 90_000 },
        )
        .not.toBe("");
    if (found === undefined) {
        throw new Error(`org contact ${digits} never appeared`);
    }
    return found;
}

export class ContactsScreenPage {
    constructor(
        readonly page: Page,
        readonly baseUrl: string,
    ) {}

    async goto(orgId: string, params: Record<string, string> = {}): Promise<void> {
        const query = new URLSearchParams(params);
        const suffix = query.toString();
        await this.page.goto(
            `${this.baseUrl}/orgs/${encodeURIComponent(orgId)}/contacts${suffix === "" ? "" : `?${suffix}`}`,
        );
    }

    async gotoContact(orgId: string, integrationId: string, contactId: string): Promise<void> {
        await this.goto(orgId, { integration_id: integrationId, contact_id: contactId });
    }

    searchBox() {
        return this.page.getByPlaceholder(t("contacts.searchPlaceholder"));
    }

    rowButton(name: string) {
        return this.page.locator(".poph-contacts__row-button").filter({ hasText: name }).first();
    }

    async expectRow(name: string, timeout = 30_000): Promise<void> {
        await expect(this.rowButton(name)).toBeVisible({ timeout });
    }

    async openRow(name: string, timeout = 30_000): Promise<void> {
        await expect(this.rowButton(name)).toBeVisible({ timeout });
        await this.rowButton(name).click();
    }

    async expectDetails(name: string, timeout = 30_000): Promise<void> {
        await expect(
            this.page.locator(".poph-contact-details__name").filter({ hasText: name }).first(),
        ).toBeVisible({ timeout });
    }

    newConversationButton() {
        return this.page.getByRole("button", { name: t("contacts.newConversation"), exact: true });
    }

    async openNewConversation(timeout = 30_000): Promise<void> {
        await expect(this.newConversationButton()).toBeVisible({ timeout });
        await this.newConversationButton().click();
    }

    messageField() {
        return this.page.getByRole("textbox", { name: t("contacts.messageLabel"), exact: true });
    }

    sendButton() {
        return this.page.getByRole("button", { name: t("contacts.send"), exact: true });
    }
}

export type { JsonRecord };

export const CUX_PRIVATE_LABEL_GUARD = "PRIVATE-LABEL-DO-NOT-DISPLAY";
export const CUX_NOW = 1764086400000;
export const CUX_FIRST_AT = 1764000000000;

export interface SyntheticOrigin {
    integration_id: string | null;
    label: string;
    kind: string;
    name?: string | null;
    first_contact_at?: number;
    last_contact_at?: number;
}

export interface SyntheticContact {
    id: string;
    name: string;
    letter: string;
    phone: string | null;
    avatar_version: string | null;
    origins: SyntheticOrigin[];
    last_contact_at: number;
    details?: Record<string, unknown> | null;
    conversations?: Array<{
        id: string;
        channel: string;
        integration_id: string | null;
        status: string;
        last_message_at: number;
        created_at: number;
    }>;
}

export interface SyntheticSource {
    integration_id: string;
    label: string;
    kind: string;
    primary_identifier?: string | null;
    owner_kind?: "agent" | "member" | null;
    owner_display_name?: string | null;
    personal: boolean;
    status: string;
    connection_state: string;
}

export interface SyntheticChannelOption extends SyntheticSource {
    available: boolean;
    open_conversation_id: string | null;
    reason: string | null;
}

export interface SyntheticSync {
    state: "never" | "syncing" | "ok" | "error" | "paused";
    last_completed_at: number | null;
    total: number;
    hidden: number;
    error_code: string | null;
}

export interface SyntheticContactsScenario {
    sources?: SyntheticSource[];
    sourcesFailCount?: number;
    orgItems?: SyntheticContact[];
    orgListMode?: "ok" | "empty" | "error" | "offline";
    channelItems?: Record<string, SyntheticContact[]>;
    channelSync?: Record<string, SyntheticSync>;
    channelListMode?: Record<string, "ok" | "error" | "offline">;
    channelsByContact?: Record<string, SyntheticChannelOption[]>;
    detailsByContact?: Record<string, Record<string, unknown>>;
    syncRequested?: string[];
}

export const CUX_SOURCE_IDS = {
    salesWa: "int_cux_sales",
    personalWa: "int_cux_personal",
    connectingWa: "int_cux_connecting",
    disconnectedWa: "int_cux_disconnected",
    unknownKind: "int_cux_email",
    emptyNever: "int_cux_empty_never",
    emptySynced: "int_cux_empty_synced",
    syncing: "int_cux_syncing",
    manyUnnamed: "int_cux_unnamed",
} as const;

export function buildCuxSources(): SyntheticSource[] {
    return [
        {
            integration_id: CUX_SOURCE_IDS.salesWa,
            label: "Sales Line",
            kind: "whatsapp",
            primary_identifier: "5511912345678",
            owner_kind: "agent",
            owner_display_name: "Support Bot",
            personal: false,
            status: "active",
            connection_state: "connected",
        },
        {
            integration_id: CUX_SOURCE_IDS.personalWa,
            label: CUX_PRIVATE_LABEL_GUARD,
            kind: "whatsapp",
            primary_identifier: "5511987654321",
            owner_kind: "member",
            owner_display_name: "Alex",
            personal: true,
            status: "active",
            connection_state: "connected",
        },
        {
            integration_id: CUX_SOURCE_IDS.connectingWa,
            label: "Helpdesk",
            kind: "whatsapp",
            primary_identifier: "5511922223333",
            owner_kind: null,
            owner_display_name: null,
            personal: false,
            status: "active",
            connection_state: "connecting",
        },
        {
            integration_id: CUX_SOURCE_IDS.disconnectedWa,
            label: "Legacy Line",
            kind: "whatsapp",
            primary_identifier: "5511933334444",
            owner_kind: "agent",
            owner_display_name: null,
            personal: false,
            status: "active",
            connection_state: "disconnected",
        },
        {
            integration_id: CUX_SOURCE_IDS.unknownKind,
            label: "Inbox Mail",
            kind: "email",
            primary_identifier: "help@example.invalid",
            owner_kind: "member",
            owner_display_name: null,
            personal: false,
            status: "active",
            connection_state: "unknown_state",
        },
    ];
}

export function buildCuxContacts(): SyntheticContact[] {
    return [
        {
            id: "ct_cux_num",
            name: "123 Reception",
            letter: "#",
            phone: "5511900001001",
            avatar_version: null,
            origins: [
                {
                    integration_id: CUX_SOURCE_IDS.salesWa,
                    label: "Sales Line",
                    kind: "whatsapp",
                    name: "123 Reception",
                    first_contact_at: CUX_FIRST_AT,
                    last_contact_at: CUX_NOW,
                },
            ],
            last_contact_at: CUX_NOW,
        },
        {
            id: "ct_cux_sym",
            name: "!Priority Desk",
            letter: "#",
            phone: "5511900001002",
            avatar_version: null,
            origins: [],
            last_contact_at: CUX_NOW - 10_000,
        },
        {
            id: "ct_cux_alice",
            name: "Alice Novak",
            letter: "A",
            phone: "5511911110001",
            avatar_version: null,
            origins: [
                {
                    integration_id: CUX_SOURCE_IDS.salesWa,
                    label: "Sales Line",
                    kind: "whatsapp",
                    name: "Alice Saved",
                    first_contact_at: CUX_FIRST_AT,
                    last_contact_at: CUX_NOW,
                },
                {
                    integration_id: CUX_SOURCE_IDS.unknownKind,
                    label: "Inbox Mail",
                    kind: "email",
                    name: "alice@example.invalid",
                    first_contact_at: CUX_FIRST_AT + 1_000,
                    last_contact_at: CUX_NOW - 5_000,
                },
                {
                    integration_id: null,
                    label: "Old Desk",
                    kind: "sms",
                    name: null,
                    first_contact_at: CUX_FIRST_AT + 2_000,
                    last_contact_at: CUX_NOW - 6_000,
                },
            ],
            last_contact_at: CUX_NOW,
            details: {
                version: 1,
                about: "Prefers morning messages",
                business: {
                    email: "alice@example.invalid",
                    website: ["https://example.invalid/alice"],
                    description: "Operations lead",
                },
            },
            conversations: [
                {
                    id: "conv_cux_alice_1",
                    channel: "whatsapp",
                    integration_id: CUX_SOURCE_IDS.salesWa,
                    status: "open",
                    last_message_at: CUX_NOW - 3_600_000,
                    created_at: CUX_FIRST_AT,
                },
                {
                    id: "conv_cux_alice_2",
                    channel: "email",
                    integration_id: CUX_SOURCE_IDS.unknownKind,
                    status: "closed",
                    last_message_at: CUX_NOW - 7_200_000,
                    created_at: CUX_FIRST_AT,
                },
            ],
        },
        {
            id: "ct_cux_alvaro",
            name: "\u00c1lvaro Costa",
            letter: "A",
            phone: "5511911110002",
            avatar_version: null,
            origins: [
                {
                    integration_id: CUX_SOURCE_IDS.unknownKind,
                    label: "Inbox Mail",
                    kind: "email",
                    name: "\u00c1lvaro Costa",
                    first_contact_at: CUX_FIRST_AT,
                    last_contact_at: CUX_NOW - 20_000,
                },
            ],
            last_contact_at: CUX_NOW - 20_000,
        },
        {
            id: "ct_cux_bruno",
            name: "Bruno Meyer",
            letter: "B",
            phone: "5511911110003",
            avatar_version: null,
            origins: [
                {
                    integration_id: CUX_SOURCE_IDS.salesWa,
                    label: "Sales Line",
                    kind: "whatsapp",
                    name: "Bruno Meyer",
                    first_contact_at: CUX_FIRST_AT,
                    last_contact_at: CUX_NOW - 30_000,
                },
            ],
            last_contact_at: CUX_NOW - 30_000,
        },
        {
            id: "ct_cux_zara",
            name: "Zara Lin",
            letter: "Z",
            phone: "5511911110004",
            avatar_version: null,
            origins: [
                {
                    integration_id: CUX_SOURCE_IDS.personalWa,
                    label: CUX_PRIVATE_LABEL_GUARD,
                    kind: "whatsapp",
                    name: "Zara",
                    first_contact_at: CUX_FIRST_AT,
                    last_contact_at: CUX_NOW - 40_000,
                },
            ],
            last_contact_at: CUX_NOW - 40_000,
        },
    ];
}

export function buildCuxUnnamedContacts(): SyntheticContact[] {
    return [1, 2, 3, 4].map((index) => ({
        id: `ct_cux_unnamed_${index}`,
        name: `551199990000${index}`,
        letter: "#",
        phone: `551199990000${index}`,
        avatar_version: null,
        origins: [
            {
                integration_id: CUX_SOURCE_IDS.manyUnnamed,
                label: "Phone Book",
                kind: "whatsapp",
                name: null,
                first_contact_at: CUX_FIRST_AT,
                last_contact_at: CUX_NOW - index * 1000,
            },
        ],
        last_contact_at: CUX_NOW - index * 1000,
    }));
}

export function buildCuxChannelOptions(): SyntheticChannelOption[] {
    return [
        {
            integration_id: CUX_SOURCE_IDS.salesWa,
            label: "Sales Line",
            kind: "whatsapp",
            primary_identifier: "5511912345678",
            owner_kind: "agent",
            owner_display_name: "Support Bot",
            personal: false,
            status: "active",
            connection_state: "connected",
            available: true,
            open_conversation_id: null,
            reason: null,
        },
        {
            integration_id: CUX_SOURCE_IDS.unknownKind,
            label: "Inbox Mail",
            kind: "email",
            primary_identifier: "help@example.invalid",
            owner_kind: "member",
            owner_display_name: "Sam",
            personal: false,
            status: "active",
            connection_state: "connected",
            available: true,
            open_conversation_id: null,
            reason: null,
        },
        {
            integration_id: CUX_SOURCE_IDS.disconnectedWa,
            label: "Legacy Line",
            kind: "whatsapp",
            primary_identifier: "5511933334444",
            owner_kind: "agent",
            owner_display_name: null,
            personal: false,
            status: "active",
            connection_state: "disconnected",
            available: false,
            open_conversation_id: null,
            reason: "channel_disconnected",
        },
        {
            integration_id: "int_cux_not_on_wa",
            label: "Backup Line",
            kind: "whatsapp",
            primary_identifier: "5511944445555",
            owner_kind: null,
            owner_display_name: null,
            personal: false,
            status: "active",
            connection_state: "connected",
            available: false,
            open_conversation_id: null,
            reason: "not_on_channel",
        },
    ];
}

function normalizeSearch(value: string): string {
    return value
        .normalize("NFD")
        .replace(/[\u0300-\u036f]/g, "")
        .toLowerCase();
}

export function sortAndIndexSyntheticContacts(items: readonly SyntheticContact[]) {
    const sorted = [...items].sort((left, right) => {
        const leftHash = left.letter === "#";
        const rightHash = right.letter === "#";
        if (leftHash !== rightHash) return leftHash ? 1 : -1;
        if (left.letter !== right.letter) return left.letter < right.letter ? -1 : 1;
        const leftName = normalizeSearch(left.name);
        const rightName = normalizeSearch(right.name);
        if (leftName !== rightName) return leftName < rightName ? -1 : 1;
        return left.id < right.id ? -1 : 1;
    });
    const counts = new Map<string, number>();
    for (const item of sorted) {
        counts.set(item.letter, (counts.get(item.letter) ?? 0) + 1);
    }
    const orderedLetters = [...counts.keys()].sort((left, right) => {
        if (left === "#") return 1;
        if (right === "#") return -1;
        return left < right ? -1 : 1;
    });
    const letters: Array<{ letter: string; count: number; offset: number }> = [];
    let offset = 0;
    for (const letter of orderedLetters) {
        const count = counts.get(letter) ?? 0;
        letters.push({ letter, count, offset });
        offset += count;
    }
    return { sorted, letters };
}

function buildDetailPayload(contact: SyntheticContact) {
    return {
        id: contact.id,
        name: contact.name,
        letter: contact.letter,
        phone: contact.phone,
        avatar_version: contact.avatar_version,
        integration_id: null,
        origins: contact.origins.map((origin) => ({
            integration_id: origin.integration_id,
            label: origin.label,
            kind: origin.kind,
            name: origin.name ?? null,
            first_contact_at: origin.first_contact_at ?? CUX_FIRST_AT,
            last_contact_at: origin.last_contact_at ?? CUX_NOW,
        })),
        first_contact_at: CUX_FIRST_AT,
        last_contact_at: contact.last_contact_at,
        updated_at: CUX_NOW,
        details: contact.details ?? null,
        details_at: contact.details ? CUX_NOW : null,
        conversations: contact.conversations ?? [],
    };
}

async function fulfillJson(route: Route, status: number, body: unknown): Promise<void> {
    await route.fulfill({
        status,
        contentType: "application/json",
        body: JSON.stringify(body),
    });
}

export async function installSyntheticContactsRoutes(
    page: Page,
    orgId: string,
    scenario: SyntheticContactsScenario,
): Promise<{ state: { sourcesAttempts: number } }> {
    const sources = scenario.sources ?? buildCuxSources();
    const orgItems = scenario.orgItems ?? buildCuxContacts();
    const state = { sourcesAttempts: 0 };
    const escaped = orgId.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const matcher = new RegExp(`/admin/v1/orgs/${escaped}/contacts(?:/[^?]*)?(?:\\?.*)?$`);

    const lookupContact = (contactId: string): SyntheticContact | undefined => {
        const direct = orgItems.find((item) => item.id === contactId);
        if (direct) return direct;
        for (const list of Object.values(scenario.channelItems ?? {})) {
            const match = list.find((item) => item.id === contactId);
            if (match) return match;
        }
        return undefined;
    };

    await page.route(matcher, async (route) => {
        const url = new URL(route.request().url());
        const basePath = `/admin/v1/orgs/${orgId}/contacts`;
        const subPath = decodeURIComponent(url.pathname).slice(basePath.length);
        const method = route.request().method();

        if (subPath === "/sources" && method === "GET") {
            state.sourcesAttempts += 1;
            if ((scenario.sourcesFailCount ?? 0) >= state.sourcesAttempts) {
                await fulfillJson(route, 500, {
                    code: "sources_failed",
                    message: "Synthetic sources failure",
                });
                return;
            }
            await fulfillJson(route, 200, { items: sources });
            return;
        }

        if (subPath === "/sync" && method === "POST") {
            const payload = route.request().postDataJSON() as { integration_id?: string };
            if (typeof payload.integration_id === "string") {
                scenario.syncRequested?.push(payload.integration_id);
            }
            await fulfillJson(route, 202, { requested: true });
            return;
        }

        const channelsMatch = /^\/([^/]+)\/channels$/.exec(subPath);
        if (channelsMatch && method === "GET") {
            const contactId = channelsMatch[1] ?? "";
            const items = scenario.channelsByContact?.[contactId] ?? buildCuxChannelOptions();
            await fulfillJson(route, 200, { items });
            return;
        }

        const refreshMatch = /^\/([^/]+)\/refresh$/.exec(subPath);
        if (refreshMatch && method === "POST") {
            const contactId = refreshMatch[1] ?? "";
            const found = lookupContact(contactId);
            if (!found) {
                await fulfillJson(route, 404, { code: "not_found", message: "Not found" });
                return;
            }
            await fulfillJson(
                route,
                200,
                scenario.detailsByContact?.[contactId] ?? buildDetailPayload(found),
            );
            return;
        }

        const detailMatch = /^\/([^/]+)$/.exec(subPath);
        if (detailMatch && method === "GET") {
            const contactId = detailMatch[1] ?? "";
            const found = lookupContact(contactId);
            if (!found) {
                await fulfillJson(route, 404, { code: "not_found", message: "Not found" });
                return;
            }
            await fulfillJson(
                route,
                200,
                scenario.detailsByContact?.[contactId] ?? buildDetailPayload(found),
            );
            return;
        }

        if (subPath === "" && method === "GET") {
            const integrationId = url.searchParams.get("integration_id");
            const mode =
                integrationId === null
                    ? (scenario.orgListMode ?? "ok")
                    : (scenario.channelListMode?.[integrationId] ?? "ok");
            if (mode === "offline") {
                await route.abort("internetdisconnected");
                return;
            }
            if (mode === "error") {
                await fulfillJson(route, 500, {
                    code: "list_failed",
                    message: "Synthetic list failure",
                });
                return;
            }
            const rawItems =
                integrationId === null
                    ? mode === "empty"
                        ? []
                        : orgItems
                    : (scenario.channelItems?.[integrationId] ?? []);
            const rawQuery = (url.searchParams.get("q") ?? "").trim();
            const q = normalizeSearch(rawQuery);
            const digits = rawQuery.replace(/\D/g, "");
            const filtered =
                q === ""
                    ? rawItems
                    : rawItems.filter(
                          (item) =>
                              normalizeSearch(item.name).includes(q) ||
                              (digits !== "" && (item.phone ?? "").includes(digits)),
                      );
            const { sorted, letters } = sortAndIndexSyntheticContacts(filtered);
            const offset = Number.parseInt(url.searchParams.get("offset") ?? "0", 10);
            const limit = Number.parseInt(url.searchParams.get("limit") ?? "100", 10);
            const sync =
                integrationId === null
                    ? null
                    : (scenario.channelSync?.[integrationId] ?? {
                          state: "ok",
                          last_completed_at: CUX_NOW,
                          total: sorted.length,
                          hidden: 0,
                          error_code: null,
                      });
            await fulfillJson(route, 200, {
                items: sorted.slice(offset, offset + limit),
                total: sorted.length,
                letters,
                sync,
            });
            return;
        }

        await route.continue();
    });

    return { state };
}

export async function saveEvidenceScreenshot(
    page: Page,
    name: string,
    attach?: (name: string, body: Buffer) => Promise<void>,
): Promise<void> {
    const body = await page.screenshot({ fullPage: false });
    if (attach) {
        await attach(name, body);
    }
    const dir = process.env.CUX_SCREENSHOT_DIR;
    if (dir && dir.trim() !== "") {
        mkdirSync(dir, { recursive: true });
        const { writeFileSync } = await import("node:fs");
        writeFileSync(join(dir, name), body);
    }
}
