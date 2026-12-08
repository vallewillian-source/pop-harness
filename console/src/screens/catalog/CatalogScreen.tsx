import { useEffect, useMemo, useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import { IconPlus, IconClose, SofaBanner, SofaButton } from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import { updateProduct, type Product } from "../../api/products";
import type { Category } from "../../api/structure";
import { useAffordance } from "../../assistant";
import { useI18n } from "../../i18n";
import { useConsoleMode } from "../../components/shell/mode";
import { CatalogHeader, type CatalogTab } from "../../components/catalog/CatalogHeader";
import { PageHeaderButtonLabel } from "../../ui/PageHeader";
import { CatalogToolbar } from "../../components/catalog/CatalogToolbar";
import { ProductsTable } from "../../components/catalog/ProductsTable";
import { CategoriesTable } from "../../components/catalog/CategoriesTable";
import { CategoryCards, ProductCards } from "../../components/catalog/CatalogCards";
import { ProductDrawer } from "../../components/catalog/ProductDrawer";
import { CategoryDrawer } from "../../components/catalog/CategoryDrawer";
import { DeleteProductDialog } from "../../components/catalog/DeleteProductDialog";
import { DeleteCategoryDialog } from "../../components/catalog/DeleteCategoryDialog";
import {
    CatalogEmpty,
    CatalogError,
    CatalogNoCategoryBanner,
    CatalogSkeleton,
} from "../../components/catalog/CatalogStates";
import {
    agentsForCategory,
    agentsForProduct,
    buildCategoryRows,
    buildProductRows,
    categoryCounts,
    emptyCategoryFilters,
    emptyProductFilters,
    productCounts,
    useCatalogData,
    visibleCategories,
    visibleProducts,
    type CategoryFilters,
    type ProductFilters,
} from "../../components/catalog/catalogData";
import "../../styles/catalog.css";

type Notice = {
    tone: "success" | "info" | "warn" | "danger";
    title: string;
    body?: string;
};

function useIsMobile(): boolean {
    const supported =
        typeof window !== "undefined" && typeof window.matchMedia === "function";
    const [mobile, setMobile] = useState(
        () => supported && window.matchMedia("(max-width: 780px)").matches,
    );
    useEffect(() => {
        if (!supported) return;
        const query = window.matchMedia("(max-width: 780px)");
        const sync = () => setMobile(query.matches);
        sync();
        query.addEventListener("change", sync);
        return () => query.removeEventListener("change", sync);
    }, [supported]);
    return mobile;
}

function failureText(failure: unknown, fallback: string): string {
    if (failure instanceof ApiError) return failure.message;
    if (failure instanceof Error && failure.message !== "") return failure.message;
    return fallback;
}

export function CatalogScreen({ tab }: { tab: CatalogTab }) {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { translate: t } = useI18n();
    const { advanced } = useConsoleMode();
    const mobile = useIsMobile();
    const data = useCatalogData(orgId);

    const base = `/orgs/${encodeURIComponent(orgId)}`;

    const [productFilters, setProductFilters] = useState<ProductFilters>(() =>
        emptyProductFilters(advanced),
    );
    const [categoryFilters, setCategoryFilters] = useState<CategoryFilters>(() =>
        emptyCategoryFilters(advanced),
    );
    const [notice, setNotice] = useState<Notice | null>(null);

    const [productOpen, setProductOpen] = useState(false);
    const [editingProduct, setEditingProduct] = useState<Product | null>(null);
    const [duplicate, setDuplicate] = useState<Product | null>(null);
    const [initialName, setInitialName] = useState("");
    const [categoryOpen, setCategoryOpen] = useState(false);
    const [editingCategory, setEditingCategory] = useState<Category | null>(null);
    const [productToDelete, setProductToDelete] = useState<Product | null>(null);
    const [categoryToDelete, setCategoryToDelete] = useState<Category | null>(null);

    useEffect(() => {
        setProductFilters((current) =>
            advanced
                ? current.status === "inactive"
                    ? { ...current, status: "all" }
                    : current
                : current.status === "archived"
                  ? { ...current, status: "active" }
                  : current,
        );
        setCategoryFilters((current) =>
            advanced
                ? current.status === "inactive"
                    ? { ...current, status: "all" }
                    : current
                : current.status === "archived"
                  ? { ...current, status: "active" }
                  : current,
        );
    }, [advanced]);

    const productScope = useMemo(
        () =>
            advanced
                ? data.products
                : data.products.filter((product) => product.status !== "archived"),
        [data.products, advanced],
    );
    const categoryScope = useMemo(
        () =>
            advanced
                ? data.categories
                : data.categories.filter((category) => category.status !== "archived"),
        [data.categories, advanced],
    );

    const filteredProducts = useMemo(
        () => visibleProducts(data.products, data.categories, productFilters, advanced),
        [data.products, data.categories, productFilters, advanced],
    );
    const filteredCategories = useMemo(
        () => visibleCategories(data.categories, data.products, categoryFilters, advanced),
        [data.categories, data.products, categoryFilters, advanced],
    );

    const productRows = useMemo(
        () => buildProductRows(filteredProducts, data.categories, data.agents),
        [filteredProducts, data.categories, data.agents],
    );
    const categoryRows = useMemo(
        () => buildCategoryRows(filteredCategories, data.products, data.agents),
        [filteredCategories, data.products, data.agents],
    );

    const productTotal = productCounts(productScope, filteredProducts, productFilters);
    const categoryTotal = categoryCounts(
        categoryScope,
        filteredCategories,
        categoryFilters,
    );

    const summary =
        tab === "products"
            ? t(
                  productTotal.active
                      ? "catalog.summaryProductsActive"
                      : "catalog.summaryProducts",
                  { shown: productTotal.shown, total: productTotal.total },
              )
            : t(
                  categoryTotal.active
                      ? "catalog.summaryCategoriesActive"
                      : "catalog.summaryCategories",
                  { shown: categoryTotal.shown, total: categoryTotal.total },
              );

    const footer =
        tab === "products"
            ? t(
                  productFilters.status === "active"
                      ? "catalog.footerProducts"
                      : "catalog.footerProductsAll",
                  { shown: filteredProducts.length, total: productTotal.total },
              )
            : t(
                  categoryFilters.status === "active"
                      ? "catalog.footerCategories"
                      : "catalog.footerCategoriesAll",
                  { shown: filteredCategories.length, total: categoryTotal.total },
              );

    const openNewProduct = () => {
        setEditingProduct(null);
        setDuplicate(null);
        setInitialName("");
        setProductOpen(true);
    };

    const openEditProduct = (product: Product) => {
        setEditingProduct(product);
        setDuplicate(null);
        setInitialName("");
        setProductOpen(true);
    };

    const openDuplicate = (product: Product) => {
        setEditingProduct(null);
        setDuplicate(product);
        setInitialName("");
        setProductOpen(true);
    };

    const openNewCategory = () => {
        setEditingCategory(null);
        setCategoryOpen(true);
    };

    const openEditCategory = (category: Category) => {
        setEditingCategory(category);
        setCategoryOpen(true);
    };

    const copy = async (value: string) => {
        try {
            if (navigator.clipboard?.writeText === undefined) {
                throw new Error("clipboard unavailable");
            }
            await navigator.clipboard.writeText(value);
            setNotice({ tone: "success", title: t("catalog.copiedId") });
        } catch {
            setNotice({ tone: "danger", title: t("catalog.copyFailed") });
        }
    };

    const archive = async (product: Product) => {
        const next = product.status === "archived" ? "active" : "archived";
        try {
            const saved = await updateProduct(orgId, product.id, product.version, {
                status: next,
            });
            data.applyProduct(saved);
            setNotice({
                tone: "success",
                title:
                    next === "archived"
                        ? t("catalog.archivedProduct")
                        : t("catalog.unarchivedProduct"),
            });
        } catch (failure) {
            setNotice({
                tone: "danger",
                title: t("catalog.actionFailed"),
                body: failureText(failure, t("catalog.actionFailed")),
            });
        }
    };

    const changeTab = (next: CatalogTab) => {
        setNotice(null);
        navigate(next === "products" ? `${base}/products` : `${base}/products/categories`);
    };

    const clearProductFilters = () => {
        setProductFilters(emptyProductFilters(advanced));
    };

    const clearCategoryFilters = () => {
        setCategoryFilters(emptyCategoryFilters(advanced));
    };

    const noCategories = data.categories.length === 0;
    const headerProductCount = noCategories
        ? 0
        : advanced
          ? data.products.length
          : data.products.filter((product) => product.status === "active").length;
    const headerCategoryCount = advanced
        ? data.categories.length
        : data.categories.filter((category) => category.status === "active").length;
    const productEmpty = noCategories || productScope.length === 0;
    const categoryEmpty = categoryScope.length === 0;
    const hasProducts = filteredProducts.length > 0;
    const hasCategories = filteredCategories.length > 0;
    const showToolbar =
        tab === "products" ? !productEmpty : !categoryEmpty;

    const deleteAgents =
        productToDelete === null || data.agents === null
            ? []
            : agentsForProduct(data.agents, productToDelete);

    const categoryProducts =
        categoryToDelete === null
            ? []
            : data.products
                  .filter((item) => item.category_id === categoryToDelete.id)
                  .map((item) => ({ id: item.id, name: item.name }));

    const categoryAgents =
        categoryToDelete === null || data.agents === null
            ? []
            : agentsForCategory(data.agents, categoryToDelete.id);

    useAffordance({
        id: "products.delete",
        kind: "commit",
        label: t("catalog.deleteProduct"),
        visible: productScope.length > 0,
        enabled: !data.loading,
        summary: t("catalog.deleteProduct"),
        commit: { risk: "R3", destructive: true },
    });

    return (
        <main className="poph-cat">
            <CatalogHeader
                tab={tab}
                productCount={headerProductCount}
                categoryCount={headerCategoryCount}
                onChangeTab={changeTab}
                action={
                    <SofaButton
                        variant="primary"
                        icon={<IconPlus size={14} aria-hidden="true" />}
                        disabled={tab === "products" && noCategories}
                        onClick={tab === "products" ? openNewProduct : openNewCategory}
                    >
                        {tab === "products" ? (
                            <PageHeaderButtonLabel
                                label={t("catalog.newProduct")}
                                short={t("catalog.newProductShort")}
                            />
                        ) : (
                            <PageHeaderButtonLabel
                                label={t("catalog.newCategory")}
                                short={t("catalog.newCategoryShort")}
                            />
                        )}
                    </SofaButton>
                }
            />

            {notice !== null && (
                <SofaBanner
                    tone={notice.tone}
                    className="poph-cat-notice"
                    title={notice.title}
                    dismissLabel={t("catalog.dismiss")}
                    onDismiss={() => setNotice(null)}
                >
                    {notice.body}
                </SofaBanner>
            )}

            {data.error !== null && !data.loading ? (
                <CatalogError
                    onRetry={() => void data.reload()}
                    onHome={() => navigate(`${base}/inicio`)}
                />
            ) : data.loading ? (
                <CatalogSkeleton />
            ) : (
                <>
                    {tab === "products" && noCategories && (
                        <CatalogNoCategoryBanner onCreate={openNewCategory} />
                    )}
                    {tab === "products" && !noCategories && hasProducts && (
                        <SofaBanner
                            tone="info"
                            className="poph-cat-banner"
                            title={t("catalog.productsBanner")}
                        />
                    )}
                    {tab === "categories" && hasCategories && (
                        <SofaBanner
                            tone="info"
                            className="poph-cat-banner"
                            title={t("catalog.categoriesBanner")}
                        />
                    )}

                    {showToolbar && !(tab === "products" && noCategories) && (
                        <CatalogToolbar
                            tab={tab}
                            advanced={advanced}
                            compact={mobile}
                            productFilters={productFilters}
                            categoryFilters={categoryFilters}
                            categories={data.categories}
                            summary={summary}
                            onChangeProduct={(change) =>
                                setProductFilters((current) => ({ ...current, ...change }))
                            }
                            onChangeCategory={(change) =>
                                setCategoryFilters((current) => ({ ...current, ...change }))
                            }
                        />
                    )}

                    {tab === "products" ? (
                        noCategories || productEmpty ? (
                            <CatalogEmpty
                                kind={noCategories ? "no-category" : "products"}
                                search=""
                                actions={
                                    noCategories ? (
                                        <>
                                            <SofaButton
                                                variant="primary"
                                                icon={
                                                    <IconPlus size={14} aria-hidden="true" />
                                                }
                                                onClick={openNewCategory}
                                            >
                                                {t("catalog.noCategoryBannerAction")}
                                            </SofaButton>
                                            <SofaButton
                                                variant="secondary"
                                                onClick={() => changeTab("categories")}
                                            >
                                                {t("catalog.emptyNoCategorySecondary")}
                                            </SofaButton>
                                        </>
                                    ) : (
                                        <SofaButton
                                            variant="primary"
                                            icon={<IconPlus size={14} aria-hidden="true" />}
                                            onClick={openNewProduct}
                                        >
                                            {t("catalog.emptyProductsAction")}
                                        </SofaButton>
                                    )
                                }
                            />
                        ) : !hasProducts ? (
                            <CatalogEmpty
                                kind="filtered-products"
                                search={productFilters.search}
                                actions={
                                    <>
                                        <SofaButton
                                            variant="primary"
                                            icon={<IconClose size={14} aria-hidden="true" />}
                                            onClick={clearProductFilters}
                                        >
                                            {t("catalog.clearFilters")}
                                        </SofaButton>
                                        <SofaButton
                                            variant="secondary"
                                            icon={<IconPlus size={14} aria-hidden="true" />}
                                            onClick={() => {
                                                setInitialName(productFilters.search);
                                                setEditingProduct(null);
                                                setDuplicate(null);
                                                setProductOpen(true);
                                            }}
                                        >
                                            {t("catalog.newProductNamed", {
                                                search: productFilters.search,
                                            })}
                                        </SofaButton>
                                    </>
                                }
                            />
                        ) : mobile ? (
                            <ProductCards rows={productRows} onOpen={openEditProduct} />
                        ) : (
                            <ProductsTable
                                rows={productRows}
                                advanced={advanced}
                                footer={footer}
                                offerSuffix={advanced}
                                onOpen={openEditProduct}
                                onDuplicate={openDuplicate}
                                onCopy={(product) => void copy(product.id)}
                                onArchive={(product) => void archive(product)}
                                onDelete={setProductToDelete}
                                onClearFilters={clearProductFilters}
                            />
                        )
                    ) : categoryEmpty ? (
                        <CatalogEmpty
                            kind="categories"
                            search=""
                            actions={
                                <SofaButton
                                    variant="primary"
                                    icon={<IconPlus size={14} aria-hidden="true" />}
                                    onClick={openNewCategory}
                                >
                                    {t("catalog.emptyCategoriesAction")}
                                </SofaButton>
                            }
                        />
                    ) : !hasCategories ? (
                        <CatalogEmpty
                            kind="filtered-categories"
                            search={categoryFilters.search}
                            actions={
                                <SofaButton
                                    variant="primary"
                                    icon={<IconClose size={14} aria-hidden="true" />}
                                    onClick={clearCategoryFilters}
                                >
                                    {t("catalog.clearFilters")}
                                </SofaButton>
                            }
                        />
                    ) : mobile ? (
                        <CategoryCards rows={categoryRows} onOpen={openEditCategory} />
                    ) : (
                        <CategoriesTable
                            rows={categoryRows}
                            advanced={advanced}
                            footer={footer}
                            onOpen={openEditCategory}
                            onCopy={(category) => void copy(category.id)}
                            onDelete={setCategoryToDelete}
                            onClearFilters={clearCategoryFilters}
                        />
                    )}
                </>
            )}

            <ProductDrawer
                orgId={orgId}
                open={productOpen}
                product={editingProduct}
                duplicate={duplicate}
                initialName={initialName}
                categories={data.categories}
                agents={data.agents}
                advanced={advanced}
                onClose={() => setProductOpen(false)}
                onSaved={(saved) => {
                    data.applyProduct(saved);
                    void data.reload(true);
                    if (saved.index_warning !== null && saved.index_warning !== undefined) {
                        setNotice({
                            tone: "warn",
                            title: t("catalog.indexWarningTitle"),
                            body: `${t("catalog.indexWarningBody")} ${saved.index_warning}`,
                        });
                        return;
                    }
                    setNotice({
                        tone: "success",
                        title:
                            editingProduct === null
                                ? t("catalog.createdProduct")
                                : t("catalog.savedProduct"),
                    });
                }}
            />

            <CategoryDrawer
                orgId={orgId}
                open={categoryOpen}
                category={editingCategory}
                categories={data.categories}
                agents={data.agents}
                onClose={() => {
                    setCategoryOpen(false);
                    void data.reload(true);
                }}
                onSaved={(saved) => {
                    data.applyCategory(saved);
                    setNotice({
                        tone: "success",
                        title:
                            editingCategory === null
                                ? t("catalog.createdCategory")
                                : t("catalog.savedCategory"),
                    });
                    if (editingCategory === null) setEditingCategory(saved);
                }}
                onAgentUpdated={data.applyAgent}
            />

            <DeleteProductDialog
                open={productToDelete !== null}
                orgId={orgId}
                product={productToDelete}
                agents={deleteAgents}
                onClose={() => setProductToDelete(null)}
                onDeleted={(warning) => {
                    const removed = productToDelete;
                    setProductToDelete(null);
                    if (removed !== null) data.removeProduct(removed.id);
                    void data.reload(true);
                    if (warning !== null) {
                        setNotice({
                            tone: "warn",
                            title: t("catalog.indexWarningDeleteTitle"),
                            body: `${t("catalog.indexWarningBody")} ${warning}`,
                        });
                        return;
                    }
                    setNotice({ tone: "success", title: t("catalog.deletedProduct") });
                }}
            />

            <DeleteCategoryDialog
                open={categoryToDelete !== null}
                orgId={orgId}
                category={categoryToDelete}
                products={categoryProducts}
                agents={categoryAgents}
                onClose={() => setCategoryToDelete(null)}
                onDeleted={() => {
                    const removed = categoryToDelete;
                    setCategoryToDelete(null);
                    if (removed !== null) data.removeCategory(removed.id);
                    void data.reload(true);
                    setNotice({
                        tone: "success",
                        title: t("catalog.deletedCategory"),
                    });
                }}
            />
        </main>
    );
}
