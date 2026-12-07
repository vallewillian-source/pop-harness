import { useEffect, useState } from "react";
import {
    IconLogOut,
    IconUser,
    SofaAvatar,
    SofaButton,
    SofaConfirmDialog,
    SofaDrawer,
    SofaSelect,
    SofaTag,
} from "@sofacoding/sofa-ui";
import type { InternalConversation } from "../../api/internalChat";
import { INTERNAL_ROLE_CREATOR } from "../../api/internalChat";
import { useI18n } from "../../i18n";
import {
    actorLabel,
    conversationTitle,
    isGroup,
    participantLabel,
    type InternalNames,
} from "../internal/internalData";

export type InternalParticipantsDrawerProps = {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    conversation: InternalConversation;
    names: InternalNames;
    memberDepartments: Record<string, string>;
    departmentNames: Record<string, string>;
    selfId: string | null;
    canWrite: boolean;
    canRemove: boolean;
    candidates: string[];
    busy: boolean;
    error: string | null;
    onAdd: (actorId: string) => void;
    onRemove: (actorId: string) => void;
    onLeave: () => void;
};

export function InternalParticipantsDrawer({
    open,
    onOpenChange,
    conversation,
    names,
    memberDepartments,
    departmentNames,
    selfId,
    canWrite,
    canRemove,
    candidates,
    busy,
    error,
    onAdd,
    onRemove,
    onLeave,
}: InternalParticipantsDrawerProps) {
    const { translate: t } = useI18n();
    const group = isGroup(conversation);
    const title = conversationTitle(conversation, names, selfId, t("internal.groupFallback"));
    const [selected, setSelected] = useState("");
    const [removeTarget, setRemoveTarget] = useState<string | null>(null);
    const [leaveOpen, setLeaveOpen] = useState(false);

    useEffect(() => {
        if (candidates.includes(selected)) return;
        setSelected(candidates[0] ?? "");
    }, [candidates, selected]);

    const count =
        conversation.participants.length === 1
            ? t("internal.participantsCountOne", { count: conversation.participants.length })
            : t("internal.participantsCountMany", { count: conversation.participants.length });

    const confirmRemove = () => {
        if (removeTarget === null) return;
        onRemove(removeTarget);
        setRemoveTarget(null);
    };

    const confirmLeave = () => {
        setLeaveOpen(false);
        onLeave();
    };

    return (
        <>
            <SofaDrawer
                open={open}
                onOpenChange={onOpenChange}
                title={t("internal.participantsDrawerTitle")}
                description={`${title} · ${count}`}
                closeLabel={t("internal.closeDialog")}
                size="sm"
                footer={
                    group && canWrite ? (
                        <SofaButton
                            variant="danger"
                            size="md"
                            icon={<IconLogOut size={14} aria-hidden="true" />}
                            disabled={busy}
                            onClick={() => setLeaveOpen(true)}
                        >
                            {t("internal.leave")}
                        </SofaButton>
                    ) : undefined
                }
            >
                <div className="poph-internal-participants">
                    {canWrite && (
                        <div className="poph-internal-participants__add">
                            <p className="poph-internal-participants__label">
                                {t("internal.addParticipantLabel")}
                            </p>
                            {candidates.length === 0 ? (
                                <p className="poph-internal-participants__empty">
                                    {t("internal.addParticipantEmpty")}
                                </p>
                            ) : (
                                <div className="poph-internal-participants__addrow">
                                    <SofaSelect
                                        className="poph-internal-participants__select"
                                        aria-label={t("internal.addParticipantLabel")}
                                        value={selected}
                                        disabled={busy}
                                        onChange={(event) => setSelected(event.target.value)}
                                    >
                                        {candidates.map((actorId) => (
                                            <option value={actorId} key={actorId}>
                                                {actorLabel(actorId, names)}
                                            </option>
                                        ))}
                                    </SofaSelect>
                                    <SofaButton
                                        variant="primary"
                                        size="md"
                                        icon={<IconUser size={14} aria-hidden="true" />}
                                        loading={busy}
                                        disabled={busy || selected === ""}
                                        onClick={() => onAdd(selected)}
                                    >
                                        {t("internal.addParticipant")}
                                    </SofaButton>
                                </div>
                            )}
                        </div>
                    )}

                    {error !== null && (
                        <p className="poph-internal-participants__error" role="alert">
                            {error}
                        </p>
                    )}

                    <ul className="poph-internal-participants__list">
                        {conversation.participants.map((participant) => {
                            const label = participantLabel(participant, names);
                            const creator = participant.role === INTERNAL_ROLE_CREATOR;
                            const self = participant.actor_id === selfId;
                            const departmentId = memberDepartments[participant.actor_id];
                            const department =
                                departmentId === undefined ? "" : departmentNames[departmentId] ?? "";
                            const removable = group && canWrite && canRemove && !self;
                            return (
                                <li className="poph-internal-participants__item" key={participant.actor_id}>
                                    <SofaAvatar name={label} size={34} identity="members" />
                                    <span className="poph-internal-participants__texts">
                                        <span className="poph-internal-participants__name">
                                            {label}
                                            {self && (
                                                <SofaTag tier="quiet">{t("internal.youTag")}</SofaTag>
                                            )}
                                        </span>
                                        {(creator || department !== "") && (
                                            <span className="poph-internal-participants__role">
                                                {creator && t("internal.creatorTag")}
                                                {creator && department !== "" ? " · " : ""}
                                                {department}
                                            </span>
                                        )}
                                    </span>
                                    {removable && (
                                        <SofaButton
                                            variant="subtle"
                                            size="sm"
                                            disabled={busy}
                                            onClick={() => setRemoveTarget(participant.actor_id)}
                                        >
                                            {t("internal.removeParticipant")}
                                        </SofaButton>
                                    )}
                                </li>
                            );
                        })}
                    </ul>
                </div>
            </SofaDrawer>

            <SofaConfirmDialog
                open={removeTarget !== null}
                onOpenChange={(next) => {
                    if (!next) setRemoveTarget(null);
                }}
                title={t("internal.removeConfirmTitle", {
                    name: removeTarget === null ? "" : actorLabel(removeTarget, names),
                })}
                description={t("internal.removeConfirmBody", {
                    name: removeTarget === null ? "" : actorLabel(removeTarget, names),
                })}
                confirmLabel={t("internal.removeParticipant")}
                cancelLabel={t("internal.cancel")}
                closeLabel={t("internal.closeDialog")}
                tone="danger"
                loading={busy}
                onConfirm={confirmRemove}
            />

            <SofaConfirmDialog
                open={leaveOpen}
                onOpenChange={setLeaveOpen}
                title={t("internal.leaveConfirmTitle", { name: title })}
                description={t("internal.leaveConfirmBody")}
                confirmLabel={t("internal.leave")}
                cancelLabel={t("internal.cancel")}
                closeLabel={t("internal.closeDialog")}
                tone="danger"
                loading={busy}
                onConfirm={confirmLeave}
            />
        </>
    );
}
