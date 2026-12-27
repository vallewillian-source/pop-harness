import type { I18n } from "../i18n/types";
import { formatContactPhone } from "./contactFormat";

type Translate = I18n["translate"];

export type ContactOriginInput = {
    kind?: string | null;
    label?: string | null;
};

export type ContactChannelInput = ContactOriginInput & {
    identifier?: string | null;
    ownerType?: string | null;
    ownerName?: string | null;
    connectionState?: string | null;
};

const integrations = {
    whatsapp: {
        icon: "whatsapp",
        color: "pop/success",
        lightCardColor: "pop/success-text-card",
        key: "contacts.integrationWhatsApp",
        format: formatContactPhone,
    },
    unknown: {
        icon: "channel",
        color: "pop/text-muted",
        lightCardColor: "pop/text-muted-card",
        key: "contacts.integrationUnknown",
        format: (value: string) => value,
    },
} as const;

function integration(kind: ContactOriginInput["kind"]) {
    return kind?.trim().toLowerCase() === "whatsapp" ? integrations.whatsapp : integrations.unknown;
}

export function contactOrigin(origin: ContactOriginInput, t: Translate) {
    const { icon, color, lightCardColor, key } = integration(origin.kind);
    const type = t(key);
    const label = origin.label?.trim();
    const text = label && label !== type ? t("contacts.originLabel", { type, label }) : type;
    return { icon, color, lightCardColor, type, text };
}

export function summarizeOrigins(origins: readonly ContactOriginInput[] | null | undefined, t: Translate) {
    const [first, ...others] = origins ?? [];
    const primary = first ? contactOrigin(first, t) : null;
    const count = others.length;
    return {
        primary,
        more: count ? t("contacts.moreOrigins", { count }) : "",
        accessibilityLabel: primary
            ? [primary.text, ...others.map(origin => contactOrigin(origin, t).text)].join(", ")
            : t("contacts.noOrigins"),
    };
}

function ownerLabel(channel: ContactChannelInput, t: Translate) {
    const name = channel.ownerName?.trim();
    switch (channel.ownerType) {
        case "assistant":
            return name ? t("contacts.assistantNamed", { name }) : t("contacts.assistant");
        case "user":
            return name ? t("contacts.userNamed", { name }) : t("contacts.internalUser");
        default:
            return name || t("contacts.ownerUnknown");
    }
}

function connectionLabel(state: ContactChannelInput["connectionState"], t: Translate) {
    switch (state) {
        case "connected": return t("contacts.connected");
        case "connecting": return t("contacts.connecting");
        case "disconnected": return t("contacts.channelDisconnected");
        default: return t("contacts.connectionUnknown");
    }
}

export function contactChannel(channel: ContactChannelInput, t: Translate) {
    const origin = contactOrigin(channel, t);
    const raw = channel.identifier?.trim();
    const identifier = raw
        ? integration(channel.kind).format(raw)
        : channel.label?.trim() || t("contacts.identifierUnknown");
    const owner = ownerLabel(channel, t);
    const connection = connectionLabel(channel.connectionState, t);
    const accessibilityLabel = [...new Set([origin.type, identifier, channel.label?.trim(), owner, connection])]
        .filter(Boolean).join(", ");
    return { ...origin, identifier, owner, connection, accessibilityLabel };
}
