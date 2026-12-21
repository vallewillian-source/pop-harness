import type { ConversationAttachment, ConversationMessage } from "@console/api/conversation";
import { parseAttachments } from "@console/components/inbox/conversationData";
import type { InboxConversation } from "@console/api/inbox";
import { formatPhone } from "@console/i18n/format";

export type Translate = (key: string, params?: Record<string, string | number>) => string;

export type OwnerKind = "human-you" | "human-other" | "ai" | "queue" | "closed";

export type MemberLineOwner = {
    actorId: string;
    name: string;
};

export type PersonRecord = {
    actorId: string;
    name: string;
};

export type MembersPage = {
    items: Array<Record<string, unknown>>;
    next_cursor: string | null;
};

export type AssigneeOption = {
    value: string;
    label: string;
};

export type OwnerAvatar =
    | {
          identity: "agents";
          name: string;
          agentId: string;
          avatarVersion: string | null;
          borderColor: string | null;
      }
    | {
          identity: "members";
          name: string;
      };

export type OwnerCardInfo = {
    kind: OwnerKind;
    title: string;
    status: string;
    avatar: OwnerAvatar | null;
    tone: "queue" | "closed" | null;
};

export type IntegrationSummary = {
    id: string;
    kind: string;
    configuration?: Record<string, unknown> | null;
};

export type WhatsappNumberMap = ReadonlyMap<string, string>;

const CHANNEL_PHONE_KEYS = ["phone", "telefone", "numero", "number"] as const;

export function personNameFallback(actorId: string): string {
    const trimmed = actorId.trim();
    if (!trimmed.startsWith("user:")) return trimmed;
    const short = trimmed.slice("user:".length);
    return short === "" ? trimmed : short;
}

export function sameActor(left: string, right: string): boolean {
    const bare = (value: string) => (value.startsWith("user:") ? value.slice(5) : value);
    return bare(left) === bare(right);
}

export function personLabel(id: string): string {
    return id.startsWith("user:") ? id.slice(5) : id;
}

function assigneeIdOf(conversation: InboxConversation): string | null {
    const assignee = conversation.assignee?.id ?? conversation.assignee_id;
    return assignee === undefined || assignee === null || assignee === "" ? null : assignee;
}

export function memberLineOwnerId(conversation: InboxConversation): string | null {
    if (conversation.agent_id !== null) return null;
    const raw = conversation.channel_owner_actor_id;
    if (typeof raw !== "string") return null;
    const trimmed = raw.trim();
    return trimmed === "" ? null : trimmed;
}

export function memberLineOwner(
    conversation: InboxConversation,
    people: readonly PersonRecord[],
): MemberLineOwner | null {
    const actorId = memberLineOwnerId(conversation);
    if (actorId === null) return null;
    const person =
        people.find((entry) => entry.actorId === actorId) ??
        people.find((entry) => sameActor(entry.actorId, actorId));
    const name = person?.name?.trim() ?? "";
    return { actorId, name: name === "" ? personNameFallback(actorId) : name };
}

export function ownerKind(conversation: InboxConversation, actorId: string | null): OwnerKind {
    if (conversation.status === "closed") return "closed";
    const type = conversation.owner_type?.toLowerCase();
    if (type === "closed") return "closed";
    if (type === "queue") return "queue";
    if (type === "agent" || type === "ai") return "ai";
    const assignee = assigneeIdOf(conversation);
    if (assignee !== null) {
        return actorId !== null && sameActor(assignee, actorId) ? "human-you" : "human-other";
    }
    if (type === "human") return "human-other";
    if (conversation.status === "transferred") return "queue";
    return "ai";
}

export function ownerCard(input: {
    conversation: InboxConversation;
    actorId: string | null;
    actorName: string;
    memberOwner: MemberLineOwner | null;
    departmentName: string;
    translate: Translate;
}): OwnerCardInfo {
    const { conversation, actorId, actorName, memberOwner, departmentName, translate: t } =
        input;
    const kind = ownerKind(conversation, actorId);
    const agentName = conversation.agent_name?.trim() ?? "";
    const noAssistant = conversation.agent_id === null;
    const assignee = conversation.assignee_id ?? "";
    const memberLabel =
        memberOwner === null ? null : t("inbox.memberWhatsapp", { name: memberOwner.name });
    if (memberOwner !== null) {
        return {
            kind,
            title: memberOwner.name,
            status: memberLabel ?? t("inbox.memberWhatsapp", { name: memberOwner.name }),
            avatar: { identity: "members", name: memberOwner.name },
            tone: null,
        };
    }
    switch (kind) {
        case "human-you":
            return {
                kind,
                title: t("conversation.ownerYou"),
                status: noAssistant
                    ? t("inbox.noAssistant")
                    : t("conversation.ownerHumanStatus"),
                avatar: {
                    identity: "members",
                    name:
                        actorName.trim() === "" ? t("conversation.ownerYou") : actorName,
                },
                tone: null,
            };
        case "human-other": {
            const who =
                assignee === "" ? t("inbox.ownerHumanLineFallback") : personLabel(assignee);
            return {
                kind,
                title: who,
                status: noAssistant
                    ? t("inbox.noAssistant")
                    : t("conversation.ownerHumanStatus"),
                avatar: { identity: "members", name: who },
                tone: null,
            };
        }
        case "ai": {
            const who = noAssistant
                ? t("inbox.noAssistant")
                : agentName === ""
                  ? t("conversation.ownerAiName")
                  : agentName;
            return {
                kind,
                title: who,
                status: noAssistant
                    ? departmentName === ""
                        ? t("conversation.ownerQueueStatusAny")
                        : t("conversation.ownerQueueStatus", { department: departmentName })
                    : t("conversation.ownerAiStatus"),
                avatar: noAssistant
                    ? null
                    : {
                          identity: "agents",
                          name: who,
                          agentId: conversation.agent_id ?? "",
                          avatarVersion: conversation.agent_avatar_version ?? null,
                          borderColor: conversation.agent_avatar_border_color ?? null,
                      },
                tone: noAssistant ? "queue" : null,
            };
        }
        case "queue":
            return {
                kind,
                title: noAssistant ? t("inbox.noAssistant") : t("conversation.ownerQueue"),
                status:
                    departmentName === ""
                        ? t("conversation.ownerQueueStatusAny")
                        : t("conversation.ownerQueueStatus", { department: departmentName }),
                avatar: null,
                tone: "queue",
            };
        case "closed":
            return {
                kind,
                title: noAssistant ? t("inbox.noAssistant") : t("conversation.ownerClosed"),
                status: t("conversation.ownerClosedStatus"),
                avatar: null,
                tone: "closed",
            };
    }
}

export function assigneeOptions(input: {
    actorId: string | null;
    assignee: string;
    memberOwner: MemberLineOwner | null;
    members: readonly string[];
    translate: Translate;
}): AssigneeOption[] {
    const { actorId, assignee, memberOwner, members, translate: t } = input;
    const options: AssigneeOption[] = [];
    const isSelf = (id: string) => actorId !== null && sameActor(id, actorId);
    if (actorId !== null) {
        const value = assignee !== "" && isSelf(assignee) ? assignee : actorId;
        options.push({ value, label: t("conversation.assignSelf") });
    }
    if (assignee !== "" && !isSelf(assignee) && !members.some((m) => sameActor(m, assignee))) {
        const label =
            memberOwner !== null && sameActor(assignee, memberOwner.actorId)
                ? memberOwner.name
                : personLabel(assignee);
        options.push({ value: assignee, label });
    }
    for (const member of members) {
        if (isSelf(member) || options.some((option) => sameActor(option.value, member))) continue;
        const label =
            memberOwner !== null && sameActor(member, memberOwner.actorId)
                ? memberOwner.name
                : personLabel(member);
        options.push({ value: member, label });
    }
    return options;
}

export function selectedAssigneeLabel(input: {
    assignee: string;
    options: readonly AssigneeOption[];
    memberOwner: MemberLineOwner | null;
    translate: Translate;
}): string {
    const { assignee, options, memberOwner, translate: t } = input;
    if (assignee === "") return t("conversation.assignNone");
    const match = options.find((option) => sameActor(option.value, assignee));
    if (match !== undefined) return match.label;
    if (memberOwner !== null && sameActor(assignee, memberOwner.actorId)) {
        return memberOwner.name;
    }
    return personLabel(assignee);
}

export function membersPath(org: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/members`;
}

function normalizedText(value: unknown): string {
    return typeof value === "string" ? value.trim() : "";
}

export function departmentMembers(page: MembersPage, departmentId: string | null): string[] {
    const found = new Map<string, string>();
    const groups = Array.isArray(page?.items) ? page.items : [];
    for (const group of groups) {
        if (group === null || typeof group !== "object") continue;
        const groupDepartment = normalizedText(group["department_id"]);
        if (departmentId !== null && groupDepartment !== departmentId) continue;
        const actorIds = group["actor_ids"];
        if (!Array.isArray(actorIds)) continue;
        for (const actor of actorIds) {
            const actorId = normalizedText(actor);
            if (actorId !== "") found.set(actorId, actorId);
        }
    }
    return Array.from(found.values()).sort();
}

export function peopleFromMembersPage(page: MembersPage): PersonRecord[] {
    const actorIds: string[] = [];
    const seen = new Set<string>();
    const names = new Map<string, string>();
    const groups = Array.isArray(page?.items) ? page.items : [];
    for (const group of groups) {
        if (group === null || typeof group !== "object") continue;
        const actors = group["actors"];
        if (Array.isArray(actors)) {
            for (const raw of actors) {
                if (raw === null || typeof raw !== "object") continue;
                const record = raw as Record<string, unknown>;
                const actorId = normalizedText(record["actor_id"]);
                const displayName = normalizedText(record["display_name"]);
                if (actorId !== "" && displayName !== "" && !names.has(actorId)) {
                    names.set(actorId, displayName);
                }
            }
        }
        const groupActors = group["actor_ids"];
        if (!Array.isArray(groupActors)) continue;
        for (const rawActor of groupActors) {
            const actorId = normalizedText(rawActor);
            if (actorId === "" || seen.has(actorId)) continue;
            seen.add(actorId);
            actorIds.push(actorId);
        }
    }
    return actorIds
        .map((actorId) => ({
            actorId,
            name: names.get(actorId) ?? personNameFallback(actorId),
        }))
        .sort((left, right) => {
            const byName = left.name.localeCompare(right.name, "en-US", { sensitivity: "base" });
            if (byName !== 0) return byName;
            return left.actorId < right.actorId ? -1 : left.actorId > right.actorId ? 1 : 0;
        });
}

export function integrationPhone(integration: IntegrationSummary): string {
    const configuration = integration.configuration;
    if (configuration === null || configuration === undefined || typeof configuration !== "object") {
        return "";
    }
    for (const key of CHANNEL_PHONE_KEYS) {
        const value = configuration[key];
        if (typeof value === "string" && value.trim() !== "") return value.trim();
    }
    return "";
}

export function whatsappNumberMap(
    integrations: readonly IntegrationSummary[],
): Map<string, string> {
    const numbers = new Map<string, string>();
    for (const item of integrations) {
        if (item.kind.trim().toLowerCase() !== "whatsapp") continue;
        const phone = formatPhone(integrationPhone(item));
        if (phone !== "") numbers.set(item.id, phone);
    }
    return numbers;
}

export function hasMultipleWhatsappNumbers(numbers: WhatsappNumberMap): boolean {
    return new Set(numbers.values()).size >= 2;
}

export function viaNumberFor(
    conversation: InboxConversation,
    numbers: WhatsappNumberMap,
): string | undefined {
    if (!hasMultipleWhatsappNumbers(numbers)) return undefined;
    const integrationId = conversation.integration_id;
    if (typeof integrationId !== "string" || integrationId === "") return undefined;
    return numbers.get(integrationId);
}

export function attachmentsFromMessages(
    messages: readonly ConversationMessage[],
): ConversationAttachment[] {
    const seen = new Set<string>();
    const list: ConversationAttachment[] = [];
    for (const message of messages) {
        for (const attachment of parseAttachments(message.attachments)) {
            if (seen.has(attachment.id)) continue;
            seen.add(attachment.id);
            list.push(attachment);
        }
    }
    return list;
}

export function formatStartedDate(locale: string, timestamp: number): string {
    try {
        return new Intl.DateTimeFormat(locale, {
            year: "numeric",
            month: "2-digit",
            day: "2-digit",
        }).format(new Date(timestamp));
    } catch {
        return new Date(timestamp).toDateString();
    }
}

export function formatStartedTime(locale: string, timestamp: number): string {
    try {
        return new Intl.DateTimeFormat(locale, {
            hour: "2-digit",
            minute: "2-digit",
        }).format(new Date(timestamp));
    } catch {
        const date = new Date(timestamp);
        return `${String(date.getHours()).padStart(2, "0")}:${String(date.getMinutes()).padStart(2, "0")}`;
    }
}

export function formatStartedAt(locale: string, timestamp: number): string {
    return `${formatStartedDate(locale, timestamp)} · ${formatStartedTime(locale, timestamp)}`;
}
