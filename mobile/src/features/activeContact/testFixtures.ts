import type {
    ActiveContactCheckBody,
    ActiveContactCheckResult,
    ActiveContactDepartment,
    ActiveContactExisting,
    ActiveContactListItem,
    ActiveContactSection,
    ActiveContactTargets,
} from "@console/api/activeContact";
import type { InternalConversation } from "@console/api/internalChat";
import type { ActiveContactClient } from "@console/contacts/useActiveContact";
import type { ActiveContactPerson } from "./activeContactView";

export const ORG_ID = "org_active";

export const PEOPLE: readonly ActiveContactPerson[] = [
    { actorId: "user:leo", name: "Leo Mendes", subtitle: "Agent · Sales" },
    {
        actorId: "user:bia",
        name: "Bia Costa",
        subtitle: "Agent · Reception",
        existingDirect: true,
    },
];

export const DEPARTMENTS: readonly ActiveContactDepartment[] = [
    { id: "dep_sales", name: "Sales" },
    { id: "dep_support", name: "Support" },
];

export function targetsResult(): ActiveContactTargets {
    return {
        sections: [
            {
                source: "org",
                label: "Company contacts",
                items: [
                    {
                        target: { kind: "contact", id: "ct_juliana" },
                        name: "Juliana Prado",
                        phone: "+5511987654321",
                        avatar_url: null,
                        origins: [{ kind: "whatsapp", label: "WhatsApp" }],
                    },
                    {
                        target: { kind: "contact", id: "ct_carlos" },
                        name: "Carlos Menezes",
                        phone: "+5521998765432",
                        avatar_url: null,
                        origins: [{ kind: "whatsapp", label: "WhatsApp" }],
                    },
                ],
                next_cursor: null,
            },
            {
                source: "int_whatsapp",
                label: "WhatsApp",
                items: [
                    {
                        target: { kind: "channel_contact", id: "cc_ana" },
                        name: "Ana Beatriz",
                        phone: "+5511912345678",
                        avatar_url: null,
                        origins: [{ kind: "whatsapp", label: "WhatsApp" }],
                    },
                ],
                next_cursor: "cursor_next",
            },
        ],
    };
}

export function filteredTargets(query: string): ActiveContactTargets {
    const term = query.trim().toLowerCase();
    if (term === "") return targetsResult();
    const sections: ActiveContactSection[] = targetsResult()
        .sections.map((section) => ({
            ...section,
            next_cursor: null,
            items: section.items.filter(
                (item: ActiveContactListItem) =>
                    item.name.toLowerCase().includes(term) ||
                    (item.phone ?? "").toLowerCase().includes(term),
            ),
        }))
        .filter((section) => section.items.length > 0);
    return { sections };
}

export function preview(
    overrides: Partial<ActiveContactCheckResult> = {},
): ActiveContactCheckResult {
    return {
        contact: { name: "Juliana Prado", phone: "+5511987654321", avatar_url: null },
        channels: [
            {
                integration_id: "int_personal",
                label: "My WhatsApp",
                personal_line: true,
                selected: true,
            },
            {
                integration_id: "int_company",
                label: "Sales line",
                personal_line: false,
                selected: false,
            },
        ],
        existing: null,
        assistant: null,
        suggested: "create",
        ...overrides,
    };
}

export function existingCompany(
    overrides: Partial<ActiveContactExisting> = {},
): ActiveContactExisting {
    return {
        conversation_id: "conv_existing",
        scope: "company",
        version: 7,
        status: "transferred",
        department: { id: "dep_sales", name: "Sales" },
        attended_by: { kind: "human", name: "Leo Mendes" },
        ...overrides,
    };
}

export function existingPersonal(
    overrides: Partial<ActiveContactExisting> = {},
): ActiveContactExisting {
    return {
        conversation_id: "conv_personal",
        scope: "personal",
        version: 3,
        status: "open",
        department: null,
        attended_by: null,
        ...overrides,
    };
}

export function internalConversation(id = "conv_internal"): InternalConversation {
    return { id } as InternalConversation;
}

export function deferred<T>() {
    let resolve!: (value: T) => void;
    let reject!: (reason?: unknown) => void;
    const promise = new Promise<T>((resolvePromise, rejectPromise) => {
        resolve = resolvePromise;
        reject = rejectPromise;
    });
    return { promise, resolve, reject };
}

export function makeClient(overrides: Partial<ActiveContactClient> = {}): ActiveContactClient {
    const client = {
        listTargets: jest.fn(
            async (_orgId: string, params?: { q?: string }) =>
                filteredTargets(params?.q ?? ""),
        ),
        check: jest.fn(async (_orgId: string, body: ActiveContactCheckBody) =>
            preview({
                assistant:
                    body.destination.kind === "department"
                        ? { agent_id: "ag_sales", name: "Sales Assistant" }
                        : null,
            }),
        ),
        open: jest.fn(async () => ({
            conversation_id: "conv_new",
            outcome: "created",
            personal: true,
        })),
        openInternal: jest.fn(async () => internalConversation()),
        ...overrides,
    };
    return client as unknown as ActiveContactClient;
}
