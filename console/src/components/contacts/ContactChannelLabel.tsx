import type { ContactChannel, ContactSource } from "../../api/contacts";
import { contactChannel } from "../../contacts/contactOrigin";
import { useI18n } from "../../i18n";
import { ContactOriginLabel } from "./ContactOriginLabel";

export function ContactChannelLabel({ channel }: { channel: ContactChannel | ContactSource }) {
    const { translate: t } = useI18n();
    const label = channel.personal ? t("contacts.personalOption") : channel.label.trim();
    const option = contactChannel({
        kind: channel.kind,
        label,
        identifier: channel.primary_identifier,
        ownerType: channel.owner_kind === "agent" ? "assistant" : channel.owner_kind === "member" ? "user" : null,
        ownerName: channel.owner_display_name,
        connectionState: channel.connection_state,
    }, t);
    return (
        <span className="poph-contact-channel">
            <span className="poph-contact-states__visually-hidden">{option.accessibilityLabel}</span>
            <span aria-hidden="true">
                <ContactOriginLabel origin={{ kind: channel.kind }} />
                <strong>{option.identifier}</strong>
                {label && label !== option.identifier && <span>{label}</span>}
            </span>
            <span aria-hidden="true">
                <span>{option.owner}</span>
                <span>{option.connection}</span>
            </span>
        </span>
    );
}
