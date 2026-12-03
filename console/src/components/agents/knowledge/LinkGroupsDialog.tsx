import { useEffect, useState } from "react";
import { SofaBanner, SofaButton, SofaCheckbox, SofaModal } from "@sofacoding/sofa-ui";
import { ApiError } from "../../../api/client";
import { linkGroup, type KnowledgeGroup } from "../../../api/knowledge";
import { useI18n } from "../../../i18n";
import { snippetCountLabel } from "./format";

export type LinkGroupsDialogProps = {
    orgId: string;
    agentId: string;
    open: boolean;
    groups: KnowledgeGroup[];
    counts: Record<string, number>;
    onClose: () => void;
    onLinked: (ids: string[]) => void;
};

export function LinkGroupsDialog({
    orgId,
    agentId,
    open,
    groups,
    counts,
    onClose,
    onLinked,
}: LinkGroupsDialogProps) {
    const { translate: t } = useI18n();
    const [selected, setSelected] = useState<string[]>([]);
    const [error, setError] = useState<string | null>(null);
    const [sending, setSending] = useState(false);

    useEffect(() => {
        if (!open) return;
        setSelected([]);
        setError(null);
        setSending(false);
    }, [open]);

    function toggle(id: string, checked: boolean) {
        setSelected((current) =>
            checked ? [...current, id] : current.filter((value) => value !== id),
        );
    }

    async function confirm() {
        if (selected.length === 0) return;
        setSending(true);
        setError(null);
        const linked: string[] = [];
        try {
            for (const id of selected) {
                await linkGroup(orgId, agentId, id);
                linked.push(id);
            }
            onLinked(linked);
            onClose();
        } catch (failure) {
            if (linked.length > 0) onLinked(linked);
            setError(
                failure instanceof ApiError
                    ? t("agentKnowledgeTab.apiError", {
                          message: failure.message,
                          code: failure.code,
                      })
                    : t("agentKnowledgeTab.linkFailed"),
            );
        } finally {
            setSending(false);
        }
    }

    return (
        <SofaModal
            open={open}
            onOpenChange={(next) => {
                if (!next && !sending) onClose();
            }}
            title={t("agentKnowledgeTab.linkTitle")}
            description={t("agentKnowledgeTab.linkDescription")}
            closeLabel={t("agentKnowledgeTab.linkClose")}
            size="sm"
            id="poph-vincular-grupos"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={sending} onClick={onClose}>
                        {t("common.cancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        type="button"
                        loading={sending}
                        disabled={selected.length === 0}
                        onClick={() => void confirm()}
                    >
                        {t("agentKnowledgeTab.linkConfirm")}
                    </SofaButton>
                </>
            }
        >
            <div className="poph-knw__link-list">
                {error !== null && (
                    <SofaBanner tone="danger" title={t("agentKnowledgeTab.linkFailed")}>
                        {error}
                    </SofaBanner>
                )}
                {groups.length === 0 ? (
                    <p className="poph-knw__link-empty">{t("agentKnowledgeTab.linkEmpty")}</p>
                ) : (
                    groups.map((group) => {
                        const count = counts[group.id];
                        return (
                            <SofaCheckbox
                                key={group.id}
                                label={group.name}
                                description={
                                    count === undefined
                                        ? group.description
                                        : snippetCountLabel(count, t)
                                }
                                checked={selected.includes(group.id)}
                                disabled={sending}
                                onChange={(event) =>
                                    toggle(group.id, event.target.checked)
                                }
                            />
                        );
                    })
                )}
            </div>
        </SofaModal>
    );
}
