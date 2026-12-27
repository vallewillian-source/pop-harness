import { useState } from "react";
import { IconUsers, IconChevronDown, SofaModal } from "@sofacoding/sofa-ui";
import type { ContactSource } from "../../api/contacts";
import { useI18n } from "../../i18n";
import { ContactChannelLabel } from "./ContactChannelLabel";

type Props = {
    sources: ContactSource[];
    selected: ContactSource | null;
    loading: boolean;
    onChange: (id: string) => void;
};

export function ContactSourcePicker({ sources, selected, loading, onChange }: Props) {
    const { translate: t } = useI18n();
    const [open, setOpen] = useState(false);
    const organization = <><IconUsers size={18} aria-hidden="true" />{t("contacts.orgOption")}</>;
    function choose(id: string) {
        setOpen(false);
        onChange(id);
    }
    return (
        <>
            <button
                type="button"
                className="poph-contacts__source"
                disabled={loading}
                aria-haspopup="dialog"
                aria-expanded={open}
                onClick={() => setOpen(true)}
            >
                <span className="poph-contact-states__visually-hidden">{t("contacts.sourceLabel")}</span>
                {loading ? t("contacts.loadingSources") : selected ? <ContactChannelLabel channel={selected} /> : organization}
                <IconChevronDown size={16} aria-hidden="true" />
            </button>
            <SofaModal open={open} onOpenChange={setOpen} size="sm"
                title={t("contacts.chooseSource")} closeLabel={t("contacts.closeDialog")}>
                <div className="poph-contact-picker">
                    <h3>{t("contacts.organizationGroup")}</h3>
                    <button type="button" aria-pressed={!selected} onClick={() => choose("")}>
                        {organization}
                    </button>
                    {sources.length > 0 && <h3>{t("contacts.channelsGroup")}</h3>}
                    {sources.map((source) => (
                        <button type="button" key={source.integration_id}
                            aria-pressed={selected?.integration_id === source.integration_id} onClick={() => choose(source.integration_id)}>
                            <ContactChannelLabel channel={source} />
                        </button>
                    ))}
                </div>
            </SofaModal>
        </>
    );
}
