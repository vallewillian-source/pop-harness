import { useEffect, useMemo, useState } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaCheckbox,
    SofaCard,
    SofaDrawer,
    SofaField,
    SofaInput,
    SofaSwitch,
    SofaTextarea,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import { updateAgent, type Agente } from "../../api/agents";
import {
    createStructure,
    updateStructure,
    type Category,
} from "../../api/structure";
import { useI18n } from "../../i18n";
import { agentOffersCategory, planCategoryLink } from "./catalogData";

const NAME_LIMIT = 120;

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

export type CategoryDrawerProps = {
    orgId: string;
    open: boolean;
    category: Category | null;
    categories: Category[];
    agents: Agente[] | null;
    onClose: () => void;
    onSaved: (category: Category) => void;
    onAgentUpdated: (agent: Agente) => void;
};

export function CategoryDrawer({
    orgId,
    open,
    category,
    categories,
    agents,
    onClose,
    onSaved,
    onAgentUpdated,
}: CategoryDrawerProps) {
    const { translate: t } = useI18n();
    const [saved, setSaved] = useState<Category | null>(null);
    const [name, setName] = useState("");
    const [description, setDescription] = useState("");
    const [active, setActive] = useState(true);
    const [linked, setLinked] = useState<string[]>([]);
    const [errorName, setErrorName] = useState<string | undefined>(undefined);
    const [general, setGeneral] = useState<string | null>(null);
    const [busy, setBusy] = useState(false);

    const current = category ?? saved;

    useEffect(() => {
        if (!open) return;
        setSaved(null);
        setName(category?.name ?? "");
        setDescription(category?.description ?? "");
        setActive(category === null || category.status === "active");
        const checked =
            category === null || agents === null
                ? []
                : agents
                      .filter((agent) => agentOffersCategory(agent, category.id))
                      .map((agent) => agent.id);
        setLinked(checked);
        setErrorName(undefined);
        setGeneral(null);
        setBusy(false);
    }, [open, category]);

    const activeAgents = useMemo(
        () => (agents ?? []).filter((agent) => agent.status === "active"),
        [agents],
    );

    const toggle = (id: string) => {
        setLinked((current) =>
            current.includes(id)
                ? current.filter((entry) => entry !== id)
                : [...current, id],
        );
    };

    async function save() {
        if (busy) return;
        setGeneral(null);
        if (name.trim() === "") {
            setErrorName(t("catalog.categoryNameRequired"));
            return;
        }
        if (name.trim().length > NAME_LIMIT) {
            setErrorName(t("catalog.categoryNameTooLong", { limit: NAME_LIMIT }));
            return;
        }
        setErrorName(undefined);
        setBusy(true);

        try {
            const payload = {
                name: name.trim(),
                description: description.trim(),
            };
            const record =
                current === null
                    ? await createStructure("categoria", orgId, payload)
                    : await updateStructure("categoria", orgId, current.id, current.version, {
                          ...payload,
                          status: active ? "active" : "inactive",
                      });
            const stored = record as Category;
            const allIds = [...categories.map((entry) => entry.id), stored.id];
            const plans = activeAgents
                .filter((agent) =>
                    linked.includes(agent.id) !== agentOffersCategory(agent, stored.id),
                )
                .filter((agent) => current !== null || linked.includes(agent.id))
                .map((agent) => ({
                    agent,
                    plan: planCategoryLink(
                        agent,
                        stored.id,
                        linked.includes(agent.id),
                        allIds,
                    ),
                }));
            const blocked = plans.some((entry) => entry.plan.kind === "blocked");
            if (blocked) {
                setSaved(stored);
                onSaved(stored);
                setBusy(false);
                setGeneral(t("catalog.categoryAgentsBlocked"));
                return;
            }
            setSaved(stored);
            onSaved(stored);

            for (const entry of plans) {
                if (entry.plan.kind !== "change") continue;
                const updated = await updateAgent(
                    orgId,
                    entry.agent.id,
                    entry.agent.version,
                    { product_category_ids: entry.plan.ids },
                );
                onAgentUpdated(updated);
            }
            onClose();
        } catch (failure) {
            setGeneral(
                failure instanceof ApiError ? failure.message : t("catalog.saveFailed"),
            );
        } finally {
            setBusy(false);
        }
    }

    const editing = current !== null;

    return (
        <SofaDrawer
            open={open}
            onOpenChange={(next) => {
                if (!next && !busy) onClose();
            }}
            title={
                editing ? t("catalog.categoryEditTitle") : t("catalog.categoryNewTitle")
            }
            description={t("catalog.categoryDrawerDescription")}
            closeLabel={t("catalog.categoryClose")}
            size="lg"
            className="poph-cat-drawer"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={busy} onClick={onClose}>
                        {t("catalog.cancel")}
                    </SofaButton>
                    <SofaButton variant="primary" loading={busy} onClick={() => void save()}>
                        {editing ? t("catalog.saveChanges") : t("catalog.createCategory")}
                    </SofaButton>
                </>
            }
        >
            <div className="poph-cat-form">
                {general !== null && (
                    <SofaBanner tone="danger" title={t("catalog.saveFailed")}>
                        {general}
                    </SofaBanner>
                )}
                <SofaField
                    label={t("catalog.categoryName")}
                    hint={t("catalog.categoryNameHint")}
                    error={errorName}
                    required
                    htmlFor="poph-cat-categoria-nome"
                >
                    {(control) => (
                        <SofaInput
                            {...withoutDescribedBy(control)}
                            value={name}
                            autoComplete="off"
                            autoFocus
                            onChange={(event) => setName(event.target.value)}
                        />
                    )}
                </SofaField>
                <SofaField
                    label={t("catalog.categoryDescription")}
                    htmlFor="poph-cat-categoria-descricao"
                >
                    {(control) => (
                        <SofaTextarea
                            {...withoutDescribedBy(control)}
                            rows={3}
                            value={description}
                            onChange={(event) => setDescription(event.target.value)}
                        />
                    )}
                </SofaField>

                <SofaCard className="poph-cat-agents">
                    <p className="poph-cat-agents__title">{t("catalog.categoryAgentsTitle")}</p>
                    <p className="poph-cat-agents__hint">{t("catalog.categoryAgentsBody")}</p>
                    {activeAgents.length === 0 && (
                        <p className="poph-cat-agents__hint">
                            {t("catalog.categoryAgentsEmpty")}
                        </p>
                    )}
                    <div className="poph-cat-agents__list">
                        {activeAgents.map((agent) => (
                            <SofaCheckbox
                                key={agent.id}
                                label={agent.name}
                                description={agent.description}
                                checked={linked.includes(agent.id)}
                                onChange={() => toggle(agent.id)}
                            />
                        ))}
                    </div>
                    <p className="poph-cat-agents__note">
                        {t("catalog.categoryAgentsUnrestricted")}
                    </p>
                </SofaCard>

                <SofaSwitch
                    label={t("catalog.categoryActive")}
                    checked={active}
                    onChange={(event) => setActive(event.target.checked)}
                />
            </div>
        </SofaDrawer>
    );
}
