import { SofaButton, SofaStatusIndicator } from "@sofacoding/sofa-ui";
import type { Product } from "../../api/products";
import type { Category } from "../../api/structure";
import { useI18n } from "../../i18n";
import { CatalogAgentChips } from "./CatalogAgentChips";
import {
    productPrice,
    statusLabelKey,
    statusTone,
    type CategoryRow,
    type ProductRow,
} from "./catalogData";

export function ProductCards({
    rows,
    onOpen,
}: {
    rows: ProductRow[];
    onOpen: (product: Product) => void;
}) {
    const { translate: t } = useI18n();

    return (
        <div className="poph-cat-cards">
            {rows.map((row) => (
                <article key={row.product.id} className="poph-cat-card">
                    <div className="poph-cat-card__top">
                        <h2 className="poph-cat-card__title">{row.product.name}</h2>
                        <SofaStatusIndicator tone={statusTone(row.product.status)}>
                            {t(statusLabelKey(row.product.status))}
                        </SofaStatusIndicator>
                    </div>
                    <p className="poph-cat-card__price">
                        <strong>{productPrice(row.product)}</strong>
                        {row.product.unit.trim() !== "" && (
                            <span> · {row.product.unit}</span>
                        )}
                    </p>
                    <div className="poph-cat-card__foot">
                        <div className="poph-cat-card__meta">
                            <CatalogAgentChips agents={row.agents} max={2} />
                        </div>
                        <div className="poph-cat-card__details">
                            <span className="poph-cat-card__category">
                                {row.category?.name ?? "—"}
                            </span>
                            <SofaButton
                                variant="secondary"
                                size="sm"
                                onClick={() => onOpen(row.product)}
                            >
                                {t("catalog.edit")}
                            </SofaButton>
                        </div>
                    </div>
                </article>
            ))}
        </div>
    );
}

export function CategoryCards({
    rows,
    onOpen,
}: {
    rows: CategoryRow[];
    onOpen: (category: Category) => void;
}) {
    const { translate: t } = useI18n();

    return (
        <div className="poph-cat-cards">
            {rows.map((row) => (
                <article key={row.category.id} className="poph-cat-card">
                    <div className="poph-cat-card__top">
                        <h2 className="poph-cat-card__title">{row.category.name}</h2>
                        <span className="poph-cat-card__count">
                            {t(
                                row.products.length === 1
                                    ? "catalog.productCountOne"
                                    : "catalog.productCountMany",
                                { count: row.products.length },
                            )}
                        </span>
                    </div>
                    {row.category.description !== "" && (
                        <p className="poph-cat-card__description">
                            {row.category.description}
                        </p>
                    )}
                    <div className="poph-cat-card__foot">
                        <CatalogAgentChips agents={row.agents} max={2} />
                        <SofaButton
                            variant="secondary"
                            size="sm"
                            onClick={() => onOpen(row.category)}
                        >
                            {t("catalog.edit")}
                        </SofaButton>
                    </div>
                </article>
            ))}
        </div>
    );
}
