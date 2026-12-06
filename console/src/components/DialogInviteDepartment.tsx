import { useCallback, useEffect, useId, useState, type FormEvent } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaField,
    SofaInput,
    SofaModal,
    SofaSkeleton,
} from "@sofacoding/sofa-ui";
import { ApiError, request } from "../api/client";
import {
    createDepartmentInvite,
    listDepartmentInvites,
    revokeDepartmentInvite,
    type DepartmentInvite,
} from "../api/departmentInvites";
import type { Department } from "../api/structure";
import {
    membersPath,
    type MembersPage,
} from "./inbox/ConversationAssignDialog";
import { useI18n } from "../i18n";
import { formatDateTime } from "../i18n/format";
import "../styles/structure.css";

export type DialogInviteDepartmentProps = {
    opened: boolean;
    onClose: () => void;
    org: string;
    department: Department | null;
};

function knownActorIds(page: MembersPage): string[] {
    const found = new Set<string>();
    for (const group of page.items) {
        for (const actor of group.actor_ids) found.add(actor);
    }
    return Array.from(found).sort();
}

function inviteFailure(
    failure: unknown,
    translate: ReturnType<typeof useI18n>["translate"],
): { text: string; code?: string } {
    if (failure instanceof ApiError) {
        if (failure.status === 409) {
            const reason = failure.message.toLowerCase();
            if (reason.includes("pending")) {
                return {
                    text: translate("structure.inviteConflictPending"),
                    code: failure.code,
                };
            }
            if (reason.includes("member") || reason.includes("belongs")) {
                return {
                    text: translate("structure.inviteConflictMember"),
                    code: failure.code,
                };
            }
            return {
                text: translate("structure.inviteConflictGeneric"),
                code: failure.code,
            };
        }
        return { text: failure.message, code: failure.code };
    }
    if (failure instanceof Error) return { text: failure.message };
    return { text: translate("structure.inviteUnexpectedError") };
}

export function DialogInviteDepartment({
    opened: isOpen,
    onClose,
    org,
    department,
}: DialogInviteDepartmentProps) {
    const { translate } = useI18n();
    const [actorId, setActorId] = useState("");
    const [actorError, setActorError] = useState<string | null>(null);
    const [sending, setSending] = useState(false);
    const [submitError, setSubmitError] = useState<{
        text: string;
        code?: string;
    } | null>(null);
    const [invites, setInvites] = useState<DepartmentInvite[]>([]);
    const [listLoading, setListLoading] = useState(false);
    const [listError, setListError] = useState<string | null>(null);
    const [revoking, setRevoking] = useState<string | null>(null);
    const [revokeError, setRevokeError] = useState<string | null>(null);
    const [suggestions, setSuggestions] = useState<string[]>([]);
    const actorFieldId = useId();
    const suggestionsId = useId();

    const departmentId = department?.id ?? null;

    const loadInvites = useCallback(async () => {
        if (departmentId === null) return;
        setListLoading(true);
        setListError(null);
        try {
            setInvites(await listDepartmentInvites(org, departmentId));
        } catch (failure) {
            setInvites([]);
            setListError(
                failure instanceof Error
                    ? failure.message
                    : translate("structure.invitesErrorTitle"),
            );
        } finally {
            setListLoading(false);
        }
    }, [departmentId, org, translate]);

    useEffect(() => {
        if (!isOpen || departmentId === null) return;
        let active = true;
        setActorId("");
        setActorError(null);
        setSubmitError(null);
        setRevokeError(null);
        setRevoking(null);
        setInvites([]);
        setListError(null);
        setListLoading(true);
        setSuggestions([]);
        listDepartmentInvites(org, departmentId)
            .then((items) => {
                if (active) setInvites(items);
            })
            .catch((failure) => {
                if (!active) return;
                setListError(
                    failure instanceof Error
                        ? failure.message
                        : translate("structure.invitesErrorTitle"),
                );
            })
            .finally(() => {
                if (active) setListLoading(false);
            });
        request<MembersPage>(membersPath(org))
            .then((page) => {
                if (active) setSuggestions(knownActorIds(page));
            })
            .catch(() => {
                if (active) setSuggestions([]);
            });
        return () => {
            active = false;
        };
    }, [isOpen, departmentId, org, translate]);

    if (!department) return null;

    async function submit(event?: FormEvent) {
        event?.preventDefault();
        if (sending || !department) return;
        const actor = actorId.trim();
        if (actor === "") {
            setActorError(translate("structure.inviteActorRequired"));
            return;
        }
        setSending(true);
        setActorError(null);
        setSubmitError(null);
        setRevokeError(null);
        try {
            const created = await createDepartmentInvite(org, department.id, actor);
            setInvites((current) => [
                created,
                ...current.filter((invite) => invite.id !== created.id),
            ]);
            setActorId("");
            setSuggestions((current) =>
                current.includes(created.actor_id)
                    ? current
                    : [...current, created.actor_id].sort(),
            );
        } catch (failure) {
            setSubmitError(inviteFailure(failure, translate));
        } finally {
            setSending(false);
        }
    }

    async function revoke(invite: DepartmentInvite) {
        if (revoking !== null || !department) return;
        setRevoking(invite.id);
        setRevokeError(null);
        try {
            await revokeDepartmentInvite(org, department.id, invite.id);
            setInvites((current) => current.filter((item) => item.id !== invite.id));
        } catch (failure) {
            setRevokeError(
                failure instanceof Error
                    ? failure.message
                    : translate("structure.revokeError"),
            );
        } finally {
            setRevoking(null);
        }
    }

    let inviteList;
    if (listLoading) {
        inviteList = (
            <div aria-busy="true" aria-label={translate("structure.invitesLoading")}>
                <SofaSkeleton lines={2} />
            </div>
        );
    } else if (listError !== null) {
        inviteList = (
            <SofaBanner tone="danger" title={translate("structure.invitesErrorTitle")}>
                <p className="poph-invite__feedback">{listError}</p>
                <SofaButton variant="secondary" size="sm" onClick={() => void loadInvites()}>
                    {translate("structure.retry")}
                </SofaButton>
            </SofaBanner>
        );
    } else if (invites.length === 0) {
        inviteList = (
            <p className="poph-invite__empty">{translate("structure.invitesEmpty")}</p>
        );
    } else {
        inviteList = (
            <ul className="poph-invite__list" aria-label={translate("structure.invitesListAria")}>
                {invites.map((invite) => (
                    <li className="poph-invite__line" key={invite.id}>
                        <div className="poph-invite__text">
                            <span className="poph-invite__actor">{invite.actor_id}</span>
                            <span className="poph-invite__meta">
                                {translate("structure.inviteInvitedBy", {
                                    actor: invite.invited_by,
                                    date: formatDateTime(invite.created_at),
                                })}
                            </span>
                        </div>
                        <SofaButton
                            variant="subtle"
                            size="sm"
                            loading={revoking === invite.id}
                            disabled={revoking !== null && revoking !== invite.id}
                            aria-label={translate("structure.revokeInviteAria", {
                                actor: invite.actor_id,
                            })}
                            onClick={() => void revoke(invite)}
                        >
                            {translate("structure.revoke")}
                        </SofaButton>
                    </li>
                ))}
            </ul>
        );
    }

    return (
        <SofaModal
            open={isOpen}
            onOpenChange={(fresh) => {
                if (!fresh && !sending) onClose();
            }}
            title={translate("structure.inviteDialogTitle", { name: department.name })}
            description={translate("structure.inviteDialogDescription")}
            closeLabel={translate("structure.inviteClose")}
            size="md"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={sending} onClick={onClose}>
                        {translate("structure.cancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        loading={sending}
                        onClick={() => void submit()}
                    >
                        {translate("structure.inviteSubmit")}
                    </SofaButton>
                </>
            }
        >
            <div className="poph-invite">
                <form
                    className="poph-invite__form"
                    onSubmit={(event) => {
                        event.preventDefault();
                        void submit(event);
                    }}
                    noValidate
                >
                    {submitError !== null && (
                        <SofaBanner tone="danger" title={translate("structure.inviteErrorTitle")}>
                            <p className="poph-invite__feedback">{submitError.text}</p>
                            {submitError.code && (
                                <p className="poph-mono-muted">
                                    {translate("structure.inviteErrorCode", {
                                        code: submitError.code,
                                    })}
                                </p>
                            )}
                        </SofaBanner>
                    )}
                    <SofaField
                        label={translate("structure.inviteActorLabel")}
                        hint={translate("structure.inviteActorHint")}
                        error={actorError ?? undefined}
                        required
                        htmlFor={actorFieldId}
                    >
                        {(control) => (
                            <SofaInput
                                id={control.id}
                                required={control.required}
                                aria-describedby={control.describedBy}
                                invalid={control.invalid}
                                list={suggestionsId}
                                placeholder={translate("structure.inviteActorPlaceholder")}
                                value={actorId}
                                autoComplete="off"
                                spellCheck={false}
                                disabled={sending}
                                onChange={(event) => setActorId(event.target.value)}
                            />
                        )}
                    </SofaField>
                    <datalist id={suggestionsId}>
                        {suggestions.map((actor) => (
                            <option key={actor} value={actor} />
                        ))}
                    </datalist>
                </form>

                <div className="poph-invite__pending">
                    <h3 className="poph-invite__title">
                        {translate("structure.invitesTitle")}
                    </h3>
                    {revokeError !== null && (
                        <SofaBanner tone="danger" title={translate("structure.revokeErrorTitle")}>
                            <p className="poph-invite__feedback">{revokeError}</p>
                        </SofaBanner>
                    )}
                    {inviteList}
                </div>
            </div>
        </SofaModal>
    );
}
