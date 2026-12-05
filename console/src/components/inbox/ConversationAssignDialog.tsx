import { useEffect, useState } from "react";
import { SofaButton, SofaField, SofaModal, SofaSelect } from "@sofacoding/sofa-ui";
import { request } from "../../api/client";
import type { InboxConversation } from "../../api/inbox";
import { useI18n } from "../../i18n";
import type { ConversationAbilities } from "./conversationData";

export type MembersPage = {
    items: Array<{ department_id: string; actor_ids: string[] }>;
    next_cursor: string | null;
};

export function membersPath(org: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/members`;
}

export function departmentMembers(page: MembersPage, departmentId: string | null): string[] {
    const found = new Map<string, string>();
    for (const group of page.items) {
        if (departmentId !== null && group.department_id !== departmentId) continue;
        for (const actor of group.actor_ids) found.set(actor, actor);
    }
    return Array.from(found.values()).sort();
}

export type ConversationAssignDialogProps = {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    orgId: string;
    conversation: InboxConversation;
    abilities: ConversationAbilities;
    actorId: string | null;
    busy: boolean;
    error: string | null;
    onAssign: (actorId: string | null) => void;
};

export function ConversationAssignDialog({
    open,
    onOpenChange,
    orgId,
    conversation,
    abilities,
    actorId,
    busy,
    error,
    onAssign,
}: ConversationAssignDialogProps) {
    const { translate: t } = useI18n();
    const [members, setMembers] = useState<string[]>([]);
    const [choice, setChoice] = useState<string>(conversation.assignee_id ?? "");

    useEffect(() => {
        setChoice(conversation.assignee_id ?? "");
    }, [conversation.assignee_id, open]);

    useEffect(() => {
        if (!open || !abilities.canAssignOthers) return;
        let active = true;
        request<MembersPage>(membersPath(orgId))
            .then((page) => {
                if (!active) return;
                setMembers(departmentMembers(page, conversation.target_department_id));
            })
            .catch(() => {
                if (!active) return;
                setMembers([]);
            });
        return () => {
            active = false;
        };
    }, [open, orgId, abilities.canAssignOthers, conversation.target_department_id]);

    const options = abilities.canAssignOthers
        ? members.filter((member) => member !== actorId)
        : [];

    return (
        <SofaModal
            open={open}
            onOpenChange={onOpenChange}
            title={t("conversation.assignTitle")}
            description={t("conversation.assignDescription")}
            closeLabel={t("conversation.closeDialog")}
            size="sm"
            footer={
                <>
                    <SofaButton variant="secondary" size="sm" onClick={() => onOpenChange(false)}>
                        {t("conversation.cancelAction")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        size="sm"
                        loading={busy}
                        onClick={() => onAssign(choice === "" ? null : choice)}
                    >
                        {t("conversation.confirmAction")}
                    </SofaButton>
                </>
            }
        >
            <SofaField label={t("conversation.assignResponsible")}>
                {({ id, describedBy, invalid }) => (
                    <SofaSelect
                        id={id}
                        aria-describedby={describedBy}
                        aria-invalid={invalid || undefined}
                        value={choice}
                        disabled={busy}
                        onChange={(event) => setChoice(event.target.value)}
                    >
                        <option value="">{t("conversation.assignNone")}</option>
                        {actorId !== null && (
                            <option value={actorId}>{t("conversation.assignSelf")}</option>
                        )}
                        {options.map((member) => (
                            <option value={member} key={member}>
                                {member}
                            </option>
                        ))}
                    </SofaSelect>
                )}
            </SofaField>
            {error !== null && (
                <p className="poph-conv-dialog__error" role="alert">
                    {error}
                </p>
            )}
        </SofaModal>
    );
}
