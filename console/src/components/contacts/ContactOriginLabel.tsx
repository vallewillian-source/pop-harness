import { IconMessage } from "@sofacoding/sofa-ui";
import { contactOrigin, type ContactOriginInput } from "../../contacts/contactOrigin";
import { useI18n } from "../../i18n";
import "../../styles/contacts.css";

export function ContactOriginLabel({ origin }: { origin: ContactOriginInput }) {
    const { translate } = useI18n();
    const { icon, color, text } = contactOrigin(origin, translate);
    return (
        <span className="poph-contact-origin-label" data-color={color}>
            {icon === "whatsapp" ? (
                <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                    <path
                        d="M4 17a9.5 9.5 0 1 1 3 3l-5 1.5Z"
                        fill="none"
                        stroke="currentColor"
                        strokeWidth="1.8"
                        strokeLinejoin="round"
                    />
                    <path d="M8 6.6c.5-.2 1-.1 1.2.4l1.1 2.5c.2.5-.2.9-.9 1.7.9 1.7 2.1 2.8 3.9 3.5l1.2-1.4c.2-.2.5-.3.9-.1l2.3 1.1c.4.2.4.6.3 1.1-.3 1.4-1.8 2.4-3.4 2.1-3.7-.8-7.1-3.6-8.3-7.2C5.8 8.9 6.6 7.1 8 6.6Z" />
                </svg>
            ) : (
                <IconMessage size={16} aria-hidden="true" />
            )}
            {text}
        </span>
    );
}
