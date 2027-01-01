import type {
    ActiveContactChannel,
    ActiveContactCheckResult,
    ActiveContactListItem,
    ActiveContactSection,
} from "../../../api/activeContact";
import type { Person } from "../../../extensions/registry";
import type { TranslationKey } from "../../../i18n/catalog";
import type {
    ActiveContactOpenSuccess,
    ActiveContactSelectedTarget,
} from "../../../contacts/activeContactState";
import type {
    TargetPickerLabels,
    TargetPickerOption,
    TargetPickerSection,
} from "../targetPicker";

export type Translate = (key: TranslationKey, params?: Record<string, string | number>) => string;

export type ActiveContactPickerRecord =
    | { readonly kind: "colleague"; readonly actorId: string; readonly name: string }
    | { readonly kind: "item"; readonly item: ActiveContactListItem };

export type ActiveContactPickerView = {
    readonly sections: readonly TargetPickerSection[];
    readonly lookup: ReadonlyMap<string, ActiveContactPickerRecord>;
};

export type BuildActiveContactPickerInput = {
    readonly people: readonly Person[];
    readonly sections: readonly ActiveContactSection[];
    readonly target: ActiveContactSelectedTarget | null;
    readonly currentActorId?: string | null;
    readonly teamLabel: string;
    readonly orgLabel: string;
};

export function activeContactLookupKey(sectionId: string, optionId: string): string {
    return `${sectionId}|${optionId}`;
}

export function activeContactInternalPath(orgId: string, conversationId: string): string {
    return `/orgs/${encodeURIComponent(orgId)}/inbox/internal/${encodeURIComponent(conversationId)}`;
}

export function activeContactConversationPath(
    orgId: string,
    conversationId: string,
    personal: boolean,
): string {
    const base = `/orgs/${encodeURIComponent(orgId)}/inbox`;
    return personal
        ? `${base}/internal/line/${encodeURIComponent(conversationId)}`
        : `${base}/${encodeURIComponent(conversationId)}`;
}

export function activeContactOpenedPath(orgId: string, opened: ActiveContactOpenSuccess): string {
    if (opened.kind === "internal") return activeContactInternalPath(orgId, opened.conversationId);
    return activeContactConversationPath(orgId, opened.conversationId, opened.personal);
}

export function activeContactPickerLabels(t: Translate): TargetPickerLabels {
    return {
        placeholder: t("activeContact.targetPlaceholder"),
        useNewNumber: t("activeContact.useNewNumber"),
        useNewNumberHint: t("activeContact.useNewNumberHint"),
        usePhone: (phone) => t("activeContact.usePhone", { phone }),
        phoneQueryHint: t("activeContact.phoneQueryHint"),
        resultsCount: (count) =>
            count === 1
                ? t("activeContact.resultsCountOne", { count })
                : t("activeContact.resultsCountMany", { count }),
        loading: t("activeContact.loading"),
        loadMore: t("activeContact.loadMore"),
        emptyTitle: t("activeContact.emptyTitle"),
        emptyBody: t("activeContact.emptyBody"),
        emptyAction: t("activeContact.emptyAction"),
        errorTitle: t("activeContact.errorTitle"),
        errorBody: t("activeContact.errorBody"),
        errorRetry: t("activeContact.errorRetry"),
    };
}

function phoneDigits(value: string | null | undefined): string {
    return (value ?? "").replace(/\D/g, "");
}

function dedupeKey(item: ActiveContactListItem): string | null {
    const digits = phoneDigits(item.phone);
    if (digits !== "") return `phone:${digits}`;
    const origins = item.origins
        .map((origin) => origin.label.trim().toLowerCase())
        .filter((label) => label !== "")
        .sort();
    return origins.length > 0 ? `origin:${origins.join("|")}` : null;
}

function itemDescription(item: ActiveContactListItem): string | undefined {
    const phone = item.phone?.trim() ?? "";
    if (phone !== "") return phone;
    const origins = item.origins
        .map((origin) => origin.label.trim())
        .filter((label) => label !== "");
    return origins.length > 0 ? origins.join(" · ") : undefined;
}

function isSelectedTarget(
    target: ActiveContactSelectedTarget | null,
    item: ActiveContactListItem,
): boolean {
    if (target === null) return false;
    if (target.kind === "contact" && item.target.kind === "contact") {
        return target.id === item.target.id;
    }
    if (target.kind === "channel_contact" && item.target.kind === "channel_contact") {
        return target.id === item.target.id;
    }
    return false;
}

export function buildActiveContactPicker(input: BuildActiveContactPickerInput): ActiveContactPickerView {
    const sections: TargetPickerSection[] = [];
    const lookup = new Map<string, ActiveContactPickerRecord>();
    const selfId = input.currentActorId?.trim() ?? "";
    const teamOptions: TargetPickerOption[] = [];
    for (const person of input.people) {
        if (selfId !== "" && person.actorId === selfId) continue;
        const selected =
            input.target !== null &&
            input.target.kind === "colleague" &&
            input.target.actorId === person.actorId;
        teamOptions.push({
            id: person.actorId,
            label: person.name,
            description: person.email?.trim() || undefined,
            avatarTone: "member",
            selected,
        });
        lookup.set(activeContactLookupKey("team", person.actorId), {
            kind: "colleague",
            actorId: person.actorId,
            name: person.name,
        });
    }
    if (teamOptions.length > 0) {
        sections.push({ id: "team", label: input.teamLabel, options: teamOptions });
    }

    const seen = new Set<string>();
    for (const section of input.sections) {
        const label =
            section.source === "org"
                ? input.orgLabel
                : section.label.trim() !== ""
                  ? section.label.trim()
                  : section.source;
        const options: TargetPickerOption[] = [];
        for (const item of section.items) {
            const key = dedupeKey(item);
            if (key !== null) {
                if (seen.has(key)) continue;
                seen.add(key);
            }
            const optionId = `${item.target.kind}:${item.target.id}`;
            const description = itemDescription(item);
            options.push({
                id: optionId,
                label: item.name,
                description,
                selected: isSelectedTarget(input.target, item),
            });
            lookup.set(activeContactLookupKey(section.source, optionId), {
                kind: "item",
                item,
            });
        }
        if (options.length > 0) {
            sections.push({ id: section.source, label, options });
        }
    }
    return { sections, lookup };
}

export function activeContactLineMissing(
    channels: readonly ActiveContactChannel[],
    effectiveIntegrationId: string | null,
): boolean {
    return channels.length > 0 && effectiveIntegrationId === null;
}

export function activeContactResultNeedsLine(result: ActiveContactCheckResult): boolean {
    return result.channels.length > 0 && !result.channels.some((channel) => channel.selected);
}

export function shortAttendantName(name: string): string {
    const first = name.trim().split(/\s+/)[0] ?? "";
    return first === "" ? name.trim() : first;
}
