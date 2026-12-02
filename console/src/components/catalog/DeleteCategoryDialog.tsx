import type { Category } from "../../api/structure";
import { deleteCategory, type CategoryProduct } from "../../api/structure";
import type { Agente } from "../../api/agents";
import { useI18n } from "../../i18n";
import { DialogExclusion } from "../DialogExclusion";

export type DeleteCategoryDialogProps = {
    open: boolean;
    orgId: string;
    category: Category | null;
    products: CategoryProduct[];
    agents: Agente[];
    onClose: () => void;
    onDeleted: () => void;
};

export function DeleteCategoryDialog({
    open,
    orgId,
    category,
    products,
    agents,
    onClose,
    onDeleted,
}: DeleteCategoryDialogProps) {
    const { translate: t } = useI18n();

    if (category === null) return null;

    const lines = [
        products.length > 0
            ? t("catalog.deleteCategoryProducts", {
                  count: products.length,
                  names: products.map((product) => product.name).join(", "),
              })
            : null,
        agents.length > 0
            ? t(
                  agents.length === 1
                      ? "catalog.deleteCategoryAgentsOne"
                      : "catalog.deleteCategoryAgentsMany",
                  {
                      count: agents.length,
                      names: agents.map((agent) => agent.name).join(", "),
                  },
              )
            : null,
    ].filter((line): line is string => line !== null);

    return (
        <DialogExclusion
            opened={open}
            onClose={onClose}
            title={t("catalog.deleteCategoryTitle", { name: category.name })}
            descricao={t("catalog.deleteCategoryBody")}
            resource={category.name}
            labelResource={t("catalog.deleteCategoryResource")}
            labelConfirm={t("catalog.deleteCategoryConfirm")}
            consequencia={
                <div className="poph-cat-impact">
                    <ul>
                        {lines.map((line) => (
                            <li key={line}>{line}</li>
                        ))}
                    </ul>
                </div>
            }
            allowForce={products.length > 0 || agents.length > 0}
            labelForce={
                products.length === 0
                    ? t("catalog.deleteCategoryForceAgents")
                    : products.length === 1
                      ? t("catalog.deleteCategoryForceOne")
                      : t("catalog.deleteCategoryForceMany", {
                            count: products.length,
                        })
            }
            descriptionForce={t("catalog.deleteCategoryForceHint")}
            onConfirm={async (force) => {
                await deleteCategory(orgId, category.id, force);
            }}
            onDelete={onDeleted}
        />
    );
}
