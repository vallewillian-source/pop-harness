import {
    IconFolder,
    IconSearch,
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaErrorState,
    SofaSkeleton,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import {
    ListEmptyState,
    type ListEmptyAction,
} from "../inbox/ListEmptyState";
import { IconSparkles } from "../shell/icons";

export function CatalogSkeleton() {
    const { translate: t } = useI18n();

    return (
        <div
            className="poph-cat-skeleton"
            aria-busy="true"
            aria-label={t("catalog.loadingLabel")}
        >
            <div className="poph-cat-skeleton__banner">
                <SofaSkeleton height={48} radius="10px" />
            </div>
            <div className="poph-cat-skeleton__body">
                <SofaSkeleton height={34} radius="10px" />
                {Array.from({ length: 5 }, (_, index) => (
                    <div key={index} className="poph-cat-skeleton__row">
                        <SofaSkeleton width="24%" height={16} />
                        <SofaSkeleton width="14%" height={16} />
                        <SofaSkeleton width="11%" height={16} />
                        <SofaSkeleton width="12%" height={16} />
                        <SofaSkeleton width="19%" height={16} />
                    </div>
                ))}
            </div>
        </div>
    );
}

export function CatalogError({
    onRetry,
    onHome,
}: {
    onRetry: () => void;
    onHome: () => void;
}) {
    const { translate: t } = useI18n();
    return (
        <SofaCard className="poph-cat-state">
            <SofaErrorState
                title={t("catalog.loadErrorTitle")}
                description={t("catalog.loadErrorBody")}
                action={
                    <>
                        <SofaButton variant="primary" onClick={onRetry}>
                            {t("catalog.retry")}
                        </SofaButton>
                        <SofaButton variant="secondary" onClick={onHome}>
                            {t("catalog.backHome")}
                        </SofaButton>
                    </>
                }
            />
        </SofaCard>
    );
}

export type CatalogEmptyProps = {
    kind:
        | "no-category"
        | "products"
        | "filtered-products"
        | "filtered-categories"
        | "categories";
    search: string;
    action?: ListEmptyAction;
    secondaryAction?: ListEmptyAction;
};

export function CatalogEmpty({ kind, search, action, secondaryAction }: CatalogEmptyProps) {
    const { translate: t } = useI18n();

    const filtered = kind === "filtered-products" || kind === "filtered-categories";
    const folder = kind === "categories" || kind === "no-category";
    const icon = folder ? (
        <IconFolder size={filtered ? 20 : 28} strokeWidth={1.5} aria-hidden="true" />
    ) : filtered ? (
        <IconSearch size={20} strokeWidth={1.5} aria-hidden="true" />
    ) : (
        <IconSparkles size={28} strokeWidth={1.5} aria-hidden="true" />
    );

    const title =
        kind === "no-category"
            ? t("catalog.emptyNoCategoryTitle")
            : kind === "categories"
              ? t("catalog.emptyCategoriesTitle")
              : kind === "filtered-products"
                ? t("catalog.filteredProductsTitle", { search })
                : kind === "filtered-categories"
                  ? t("catalog.filteredCategoriesTitle", { search })
                  : t("catalog.emptyProductsTitle");

    const description =
        kind === "no-category"
            ? t("catalog.emptyNoCategoryBody")
            : kind === "categories"
              ? t("catalog.emptyCategoriesBody")
              : kind === "filtered-products"
                ? t("catalog.filteredProductsBody")
                : kind === "filtered-categories"
                  ? t("catalog.filteredCategoriesBody")
                  : t("catalog.emptyProductsBody");

    return (
        <ListEmptyState
            tone={filtered ? "result" : "page"}
            icon={icon}
            title={title}
            description={description}
            action={action}
            secondaryAction={secondaryAction}
        />
    );
}

export function CatalogNoCategoryBanner({ onCreate }: { onCreate: () => void }) {
    const { translate: t } = useI18n();
    return (
        <SofaBanner
            tone="warn"
            className="poph-cat-banner"
            title={t("catalog.noCategoryBannerTitle")}
            action={
                <SofaButton variant="secondary" size="sm" onClick={onCreate}>
                    {t("catalog.noCategoryBannerAction")}
                </SofaButton>
            }
        >
            {t("catalog.noCategoryBannerBody")}
        </SofaBanner>
    );
}
