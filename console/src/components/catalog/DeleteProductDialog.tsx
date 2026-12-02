import { useEffect, useRef, useState } from "react";
import { ApiError } from "../../api/client";
import {
    deleteProduct,
    refusalCount,
    type CartCount,
    type Product,
} from "../../api/products";
import type { Agente } from "../../api/agents";
import { useI18n } from "../../i18n";
import { DialogExclusion } from "../DialogExclusion";

export type DeleteProductDialogProps = {
    open: boolean;
    orgId: string;
    product: Product | null;
    agents: Agente[];
    onClose: () => void;
    onDeleted: (warning: string | null) => void;
};

export function DeleteProductDialog({
    open,
    orgId,
    product,
    agents,
    onClose,
    onDeleted,
}: DeleteProductDialogProps) {
    const { translate: t } = useI18n();
    const warning = useRef<string | null>(null);
    const [carts, setCarts] = useState<CartCount | null>(null);

    useEffect(() => {
        if (open) {
            warning.current = null;
            setCarts(null);
        }
    }, [open]);

    if (product === null) return null;

    const names = agents.map((agent) => agent.name).join(", ");
    const agentsLine =
        agents.length === 0
            ? t("catalog.deleteProductAgentsNone")
            : agents.length === 1
              ? t("catalog.deleteProductAgentsOne", { names })
              : t("catalog.deleteProductAgentsMany", { count: agents.length, names });

    return (
        <DialogExclusion
            opened={open}
            onClose={onClose}
            title={t("catalog.deleteProductTitle", { name: product.name })}
            descricao={t("catalog.deleteProductBody")}
            resource={product.name}
            labelResource={t("catalog.deleteProductResource")}
            labelConfirm={t("catalog.deleteProductConfirm")}
            consequencia={
                <div className="poph-cat-impact">
                    <ul>
                        <li>{agentsLine}</li>
                        <li>{t("catalog.deleteProductCarts")}</li>
                        {carts !== null && (
                            <li>
                                {t("products.deleteCartsConflict", {
                                    items: t(
                                        carts.cartItems === 1
                                            ? "products.deleteCartItemOne"
                                            : "products.deleteCartItemMany",
                                        { count: carts.cartItems },
                                    ),
                                    carts: t(
                                        carts.carts === 1
                                            ? "products.deleteCartOne"
                                            : "products.deleteCartMany",
                                        { count: carts.carts },
                                    ),
                                })}
                            </li>
                        )}
                    </ul>
                </div>
            }
            allowForce
            labelForce={t("catalog.deleteProductForce")}
            descriptionForce={t("catalog.deleteProductForceHint")}
            onConfirm={async (force) => {
                try {
                    const result = await deleteProduct(orgId, product.id, force);
                    warning.current = result.index_warning ?? null;
                } catch (failure) {
                    if (failure instanceof ApiError && failure.status === 409) {
                        setCarts(refusalCount(failure.details));
                    }
                    throw failure;
                }
            }}
            onDelete={() => onDeleted(warning.current)}
        />
    );
}
