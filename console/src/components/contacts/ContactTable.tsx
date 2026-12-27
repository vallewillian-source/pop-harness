import type { ContactItem } from "../../api/contacts";
import { summarizeOrigins } from "../../contacts/contactOrigin";
import type { ContactIndex } from "../../contacts/contactIndex";
import { useI18n } from "../../i18n";
import { ContactAvatar } from "./ContactAvatar";
import { ContactOriginLabel } from "./ContactOriginLabel";

type Props = {
    orgId: string;
    index: ContactIndex;
    items: ContactItem[];
    onOpen: (id: string, target: HTMLElement) => void;
};

export function ContactTable({ orgId, index, items, onOpen }: Props) {
    const { translate: t } = useI18n();
    return (
        <table className="poph-contacts__table" aria-label={t("contacts.listLabel")}>
            <thead>
                <tr>
                    <th scope="col">{t("contacts.columnName")}</th>
                    <th scope="col">{t("contacts.columnOrigin")}</th>
                </tr>
            </thead>
            {index.sections.map(({ letter, itemOffset, count }) => (
                <tbody key={letter} data-letter={letter}>
                    <tr>
                        <th colSpan={2} scope="rowgroup" style={{ height: index.sectionHeight }}
                            aria-label={letter === "#" ? t("contacts.otherCharacters") : letter}>
                            {letter}
                        </th>
                    </tr>
                    {items.slice(itemOffset, itemOffset + count).map((item) => {
                        const summary = summarizeOrigins(item.origins, t);
                        const name = item.name.trim() || t("contacts.unnamed");
                        return (
                            <tr key={item.id} style={{ height: index.rowHeight }}
                                onClick={(event) => event.currentTarget.querySelector("button")?.click()}>
                                <td>
                                    <button
                                        type="button"
                                        className="poph-contacts__row-button"
                                        data-contact-id={item.id}
                                        aria-haspopup="dialog"
                                        onClick={(event) => {
                                            event.stopPropagation();
                                            onOpen(item.id, event.currentTarget);
                                        }}
                                    >
                                        <ContactAvatar orgId={orgId} contactId={item.id}
                                            name={name} version={item.avatar_version} size={36} />
                                        <span className="poph-contacts__row-name" title={name}>{name}</span>
                                    </button>
                                </td>
                                <td>
                                    <span className="poph-contacts__origin" role="group"
                                        aria-label={summary.accessibilityLabel} title={summary.accessibilityLabel}>
                                        {item.origins?.[0] ? (
                                            <ContactOriginLabel origin={item.origins[0]} />
                                        ) : (
                                            <span className="poph-contacts__origin-empty">
                                                {t("contacts.noOrigins")}
                                            </span>
                                        )}
                                        {summary.more && <span className="poph-contacts__origin-more">{summary.more}</span>}
                                    </span>
                                </td>
                            </tr>
                        );
                    })}
                </tbody>
            ))}
        </table>
    );
}
