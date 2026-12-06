import { useEffect, useState } from "react";
import { SofaBanner, SofaButton, SofaModal } from "@sofacoding/sofa-ui";
import {
    acceptDepartmentInvite,
    declineDepartmentInvite,
    type DepartmentInvite,
} from "../../api/departmentInvites";
import { useI18n } from "../../i18n";

type Answer = "accept" | "decline";

export type DepartmentInviteModalProps = {
    org: string;
    invite: DepartmentInvite | null;
    open: boolean;
    onOpenChange: (open: boolean) => void;
    onResolved?: () => void;
};

export function DepartmentInviteModal({
    org,
    invite,
    open,
    onOpenChange,
    onResolved,
}: DepartmentInviteModalProps) {
    const { translate } = useI18n();
    const [answer, setAnswer] = useState<Answer | null>(null);
    const [error, setError] = useState<string | null>(null);

    useEffect(() => {
        if (!open) return;
        setAnswer(null);
        setError(null);
    }, [open, invite]);

    if (invite === null) return null;
    const currentInvite = invite;

    async function respond(kind: Answer) {
        setAnswer(kind);
        setError(null);
        try {
            if (kind === "accept") {
                await acceptDepartmentInvite(org, currentInvite.id);
            } else {
                await declineDepartmentInvite(org, currentInvite.id);
            }
            onResolved?.();
            onOpenChange(false);
        } catch (failure) {
            setError(
                failure instanceof Error
                    ? failure.message
                    : translate("navigation.departmentInviteError"),
            );
        } finally {
            setAnswer(null);
        }
    }

    return (
        <SofaModal
            open={open}
            onOpenChange={onOpenChange}
            title={translate("navigation.departmentInviteTitle", {
                name: invite.department_name,
            })}
            description={translate("navigation.departmentInviteDescription", {
                name: invite.department_name,
            })}
            closeLabel={translate("navigation.departmentInviteClose")}
            size="sm"
            footer={
                <>
                    <SofaButton
                        variant="secondary"
                        disabled={answer !== null}
                        onClick={() => void respond("decline")}
                    >
                        {translate("navigation.departmentInviteDecline")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        loading={answer === "accept"}
                        disabled={answer !== null}
                        onClick={() => void respond("accept")}
                    >
                        {translate("navigation.departmentInviteAccept")}
                    </SofaButton>
                </>
            }
        >
            {error !== null && (
                <SofaBanner
                    tone="danger"
                    title={translate("navigation.departmentInviteErrorTitle")}
                >
                    {error}
                </SofaBanner>
            )}
        </SofaModal>
    );
}
