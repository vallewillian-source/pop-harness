import { useEffect, useState } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaDrawer,
    SofaEmptyState,
    SofaSwitch,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import type { Agente } from "../../api/agents";
import { linkGroup, unlinkGroup } from "../../api/knowledge";
import { useI18n } from "../../i18n";
import { agentInitials, type KnowledgeRow } from "./libraryData";

export type LinksDrawerProps = {
    orgId: string;
    open: boolean;
    row: KnowledgeRow | null;
    agents: Agente[];
    onClose: () => void;
    onSaved: () => void;
    onWarning: (warning: string | null) => void;
};

function failureText(failure: unknown): string {
    if (failure instanceof ApiError) {
        return `${failure.message} (${failure.code})`;
    }
    return failure instanceof Error ? failure.message : String(failure);
}

export function LinksDrawer({
    orgId,
    open,
    row,
    agents,
    onClose,
    onSaved,
    onWarning,
}: LinksDrawerProps) {
    const { translate: t } = useI18n();
    const [checked, setChecked] = useState<string[]>([]);
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState<string | null>(null);

    useEffect(() => {
        if (!open) return;
        setChecked(row?.group.agents ?? []);
        setBusy(false);
        setError(null);
    }, [open, row]);

    const toggle = (id: string) => {
        setChecked((current) =>
            current.includes(id)
                ? current.filter((entry) => entry !== id)
                : [...current, id],
        );
    };

    const save = async () => {
        if (row === null || busy) return;
        const linked = row.group.agents ?? [];
        const next = new Set(checked);
        const toLink = checked.filter((id) => !linked.includes(id));
        const toUnlink = linked.filter((id) => !next.has(id));
        if (toLink.length === 0 && toUnlink.length === 0) {
            onClose();
            return;
        }
        setBusy(true);
        setError(null);
        try {
            let warning: string | null = null;
            for (const agentId of toLink) {
                const notice = await linkGroup(orgId, agentId, row.group.id);
                warning = warning ?? notice;
            }
            for (const agentId of toUnlink) {
                const notice = await unlinkGroup(orgId, agentId, row.group.id);
                warning = warning ?? notice;
            }
            onWarning(warning);
            onSaved();
            onClose();
        } catch (failure) {
            setError(failureText(failure));
        } finally {
            setBusy(false);
        }
    };

    return (
        <SofaDrawer
            open={open}
            onOpenChange={(next) => {
                if (!next && !busy) onClose();
            }}
            title={t("library.linksTitle")}
            description={
                row === null
                    ? undefined
                    : t("library.linksDescription", {
                          count: row.snippets,
                          name: row.group.name,
                      })
            }
            closeLabel={t("library.linksClose")}
            size="lg"
            className="poph-klib-drawer"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={busy} onClick={onClose}>
                        {t("library.linksCancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        loading={busy}
                        disabled={row === null}
                        onClick={() => void save()}
                    >
                        {t("library.linksSave")}
                    </SofaButton>
                </>
            }
        >
            {row !== null && (
                <div className="poph-klib-links">
                    <SofaCard padding="md" className="poph-klib-links__summary">
                        <span className="poph-klib-links__name">{row.group.name}</span>
                        <span className="poph-klib-links__hint">
                            {t("library.linksGroupHint", {
                                count: row.snippets,
                                description:
                                    row.group.description !== ""
                                        ? row.group.description
                                        : t("library.groupsPanelHint"),
                            })}
                        </span>
                    </SofaCard>

                    {error !== null && (
                        <SofaBanner tone="danger" title={t("library.linksFailed")}>
                            {error}
                        </SofaBanner>
                    )}

                    {agents.length === 0 ? (
                        <SofaEmptyState
                            title={t("library.linksEmptyTitle")}
                            description={t("library.linksEmptyBody")}
                        />
                    ) : (
                        <div className="poph-klib-links__list">
                            {agents.map((agent) => {
                                const on = checked.includes(agent.id);
                                return (
                                    <div key={agent.id} className="poph-klib-links__row">
                                        <span
                                            className="poph-klib-avatar"
                                            aria-hidden="true"
                                        >
                                            {agentInitials(agent.name)}
                                        </span>
                                        <span className="poph-klib-links__texts">
                                            <span className="poph-klib-links__agent">
                                                {agent.name}
                                            </span>
                                            <span className="poph-klib-links__description">
                                                {agent.description !== ""
                                                    ? agent.description
                                                    : agent.slug}
                                            </span>
                                        </span>
                                        <span
                                            className={
                                                on
                                                    ? "poph-klib-links__state poph-klib-links__state--on"
                                                    : "poph-klib-links__state"
                                            }
                                        >
                                            {on
                                                ? t("library.linksOn")
                                                : t("library.linksOff")}
                                        </span>
                                        <SofaSwitch
                                            className="poph-klib-links__switch"
                                            label={
                                                <span className="sofa-visually-hidden">
                                                    {agent.name}
                                                </span>
                                            }
                                            checked={on}
                                            disabled={busy}
                                            onChange={() => toggle(agent.id)}
                                        />
                                    </div>
                                );
                            })}
                        </div>
                    )}

                    <SofaBanner tone="info" title={t("library.linksInfo")} />
                </div>
            )}
        </SofaDrawer>
    );
}
