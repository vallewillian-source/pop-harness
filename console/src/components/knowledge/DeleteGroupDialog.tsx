import { useEffect, useState } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaField,
    SofaInput,
    SofaModal,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import { deleteGroup } from "../../api/knowledge";
import { useI18n } from "../../i18n";
import type { KnowledgeRow } from "./libraryData";

export type DeleteGroupDialogProps = {
    orgId: string;
    open: boolean;
    row: KnowledgeRow | null;
    onClose: () => void;
    onDeleted: (id: string) => void;
};

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

function failureText(failure: unknown): string {
    if (failure instanceof ApiError) return `${failure.message} (${failure.code})`;
    return failure instanceof Error ? failure.message : String(failure);
}

export function DeleteGroupDialog({
    orgId,
    open,
    row,
    onClose,
    onDeleted,
}: DeleteGroupDialogProps) {
    const { translate: t } = useI18n();
    const [typed, setTyped] = useState("");
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState<string | null>(null);

    useEffect(() => {
        if (!open) return;
        setTyped("");
        setBusy(false);
        setError(null);
    }, [open, row]);

    if (row === null) return null;

    const confirmed = typed === row.group.name;

    const titles = row.items
        .slice(0, 4)
        .map((item) => item.title)
        .join(", ");
    const extra = row.items.length - 4;
    const snippetTitles =
        extra > 0
            ? `${titles}${t("knowledge.deleteGroupMoreItems", { count: extra })}`
            : titles;
    const agentNames = row.agents.map((agent) => agent.name).join(", ");

    const impact =
        row.snippets === 0
            ? t("knowledge.deleteGroupEmpty")
            : t(
                  row.snippets === 1
                      ? "knowledge.deleteGroupItemsOne"
                      : "knowledge.deleteGroupItemsMany",
                  { count: row.snippets, titles: snippetTitles },
              );
    const links =
        row.agents.length === 0
            ? t("knowledge.deleteGroupNoAgents")
            : t(
                  row.agents.length === 1
                      ? "knowledge.deleteGroupAgentsOne"
                      : "knowledge.deleteGroupAgentsMany",
                  { count: row.agents.length, names: agentNames },
              );

    const remove = async () => {
        if (!confirmed || busy) return;
        setBusy(true);
        setError(null);
        try {
            await deleteGroup(orgId, row.group.id);
            onDeleted(row.group.id);
            onClose();
        } catch (failure) {
            setError(failureText(failure));
        } finally {
            setBusy(false);
        }
    };

    return (
        <SofaModal
            open={open}
            onOpenChange={(next) => {
                if (!next && !busy) onClose();
            }}
            title={t("library.deleteTitle", { name: row.group.name })}
            description={t("library.deleteBody")}
            closeLabel={t("library.deleteClose")}
            size="sm"
            id="poph-klib-excluir-grupo"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={busy} onClick={onClose}>
                        {t("library.deleteCancel")}
                    </SofaButton>
                    <SofaButton
                        variant="danger"
                        loading={busy}
                        disabled={!confirmed}
                        onClick={() => void remove()}
                    >
                        {t("library.deleteConfirm")}
                    </SofaButton>
                </>
            }
        >
            <div className="poph-klib-delete">
                <div className="poph-klib-delete__impact">
                    <p>{impact}</p>
                    <p>{links}</p>
                </div>

                {error !== null && (
                    <SofaBanner tone="danger" title={t("library.deleteFailed")}>
                        {error}
                    </SofaBanner>
                )}

                <SofaField
                    label={t("library.deleteType")}
                    hint={t("library.deleteTypeHint", { name: row.group.name })}
                    required
                    htmlFor="poph-klib-excluir-nome"
                >
                    {(control) => (
                        <SofaInput
                            {...withoutDescribedBy(control)}
                            value={typed}
                            autoComplete="off"
                            autoFocus
                            onChange={(event) => setTyped(event.target.value)}
                        />
                    )}
                </SofaField>
            </div>
        </SofaModal>
    );
}
