import { useEffect, useMemo, useState } from "react";
import {
    SofaAvatar,
    SofaButton,
    SofaCheckbox,
    SofaField,
    SofaInput,
    SofaModal,
    SofaRadio,
    SofaSearchField,
    SofaSegmentedPresets,
    SofaTag,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { actorLabel, type InternalNames } from "../internal/internalData";

export type NewInternalConversationType = "direct" | "group";

export type NewInternalConversationInput = {
    type: NewInternalConversationType;
    title: string | null;
    participantIds: string[];
};

export type InternalNewConversationModalProps = {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    initialType?: NewInternalConversationType;
    actors: string[];
    names: InternalNames;
    creating: boolean;
    error: string | null;
    onCreate: (input: NewInternalConversationInput) => void;
};

export function InternalNewConversationModal({
    open,
    onOpenChange,
    initialType = "direct",
    actors,
    names,
    creating,
    error,
    onCreate,
}: InternalNewConversationModalProps) {
    const { translate: t } = useI18n();
    const [type, setType] = useState<NewInternalConversationType>(initialType);
    const [name, setName] = useState("");
    const [search, setSearch] = useState("");
    const [selected, setSelected] = useState<string[]>([]);
    const [attempted, setAttempted] = useState(false);

    useEffect(() => {
        if (!open) return;
        setType(initialType);
        setName("");
        setSearch("");
        setSelected([]);
        setAttempted(false);
    }, [open, initialType]);

    const filtered = useMemo(() => {
        const query = search.trim().toLowerCase();
        if (query === "") return actors;
        return actors.filter((actorId) => {
            const label = actorLabel(actorId, names).toLowerCase();
            return label.includes(query) || actorId.toLowerCase().includes(query);
        });
    }, [actors, names, search]);

    const group = type === "group";
    const invalidName = group && name.trim() === "";
    const invalidMembers = selected.length === 0;
    const showNameError = attempted && invalidName;
    const showMembersError = attempted && invalidMembers;

    const toggle = (actorId: string) => {
        if (group) {
            setSelected((previous) =>
                previous.includes(actorId)
                    ? previous.filter((known) => known !== actorId)
                    : [...previous, actorId],
            );
            return;
        }
        setSelected([actorId]);
    };

    const submit = () => {
        if (creating) return;
        setAttempted(true);
        if (invalidMembers || invalidName) return;
        onCreate({
            type,
            title: group ? name.trim() : null,
            participantIds: selected,
        });
    };

    return (
        <SofaModal
            open={open}
            onOpenChange={onOpenChange}
            title={t("internal.modalTitle")}
            closeLabel={t("internal.closeDialog")}
            size="md"
            footer={
                <>
                    <SofaButton
                        variant="secondary"
                        size="md"
                        disabled={creating}
                        onClick={() => onOpenChange(false)}
                    >
                        {t("internal.cancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        size="md"
                        loading={creating}
                        disabled={creating}
                        onClick={submit}
                    >
                        {t("internal.startConversation")}
                    </SofaButton>
                </>
            }
        >
            <div className="poph-internal-new">
                <SofaSegmentedPresets
                    label={t("internal.typeLabel")}
                    value={type}
                    onChange={setType}
                    items={[
                        { id: "direct", label: t("internal.typeDirect") },
                        { id: "group", label: t("internal.typeGroup") },
                    ]}
                />

                {group && (
                    <SofaField
                        label={t("internal.groupNameLabel")}
                        required
                        error={showNameError ? t("internal.groupNameRequired") : undefined}
                    >
                        {({ id, describedBy, invalid, required }) => (
                            <SofaInput
                                id={id}
                                aria-describedby={describedBy}
                                invalid={invalid}
                                required={required}
                                value={name}
                                maxLength={120}
                                placeholder={t("internal.groupNamePlaceholder")}
                                onChange={(event) => setName(event.target.value)}
                            />
                        )}
                    </SofaField>
                )}

                <div className="poph-internal-new__members">
                    <p className="poph-internal-new__label">{t("internal.selectMembersLabel")}</p>
                    <SofaSearchField
                        label={t("internal.searchLabel")}
                        value={search}
                        onValueChange={setSearch}
                        placeholder={t("internal.searchPlaceholder")}
                        clearLabel={t("internal.clearFilters")}
                        size="md"
                    />
                    {showMembersError && (
                        <p className="poph-internal-new__error" role="alert">
                            {group ? t("internal.membersRequired") : t("internal.memberRequiredDirect")}
                        </p>
                    )}
                    {filtered.length === 0 ? (
                        <p className="poph-internal-new__empty">{t("internal.membersEmpty")}</p>
                    ) : group ? (
                        <fieldset className="poph-internal-new__options">
                            <legend className="poph-internal-new__legend">
                                {t("internal.selectMembersLabel")}
                            </legend>
                            {filtered.map((actorId) => (
                                <div className="poph-internal-new__option" key={actorId}>
                                    <SofaAvatar
                                        name={actorLabel(actorId, names)}
                                        size={28}
                                        identity="members"
                                    />
                                    <SofaCheckbox
                                        label={actorLabel(actorId, names)}
                                        checked={selected.includes(actorId)}
                                        onChange={() => toggle(actorId)}
                                    />
                                </div>
                            ))}
                        </fieldset>
                    ) : (
                        <fieldset className="poph-internal-new__options">
                            <legend className="poph-internal-new__legend">
                                {t("internal.selectMembersLabel")}
                            </legend>
                            {filtered.map((actorId) => (
                                <div className="poph-internal-new__option" key={actorId}>
                                    <SofaAvatar
                                        name={actorLabel(actorId, names)}
                                        size={28}
                                        identity="members"
                                    />
                                    <SofaRadio
                                        name="poph-internal-direct-member"
                                        label={actorLabel(actorId, names)}
                                        checked={selected.includes(actorId)}
                                        onChange={() => toggle(actorId)}
                                    />
                                </div>
                            ))}
                        </fieldset>
                    )}
                    {selected.length > 0 && (
                        <p className="poph-internal-new__count">
                            <SofaTag tier="quiet">
                                {t("internal.membersSelectedCount", { count: selected.length })}
                            </SofaTag>
                        </p>
                    )}
                </div>

                {error !== null && (
                    <p className="poph-internal-new__error" role="alert">
                        {error}
                    </p>
                )}
            </div>
        </SofaModal>
    );
}
