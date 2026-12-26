import { expect, type Page } from "@playwright/test";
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
