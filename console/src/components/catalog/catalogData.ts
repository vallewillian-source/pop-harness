import { useCallback, useEffect, useRef, useState } from "react";
import type { Agente } from "../../api/agents";
import type { Category } from "../../api/structure";
import {
    listCategories,
    listProducts,
    loadAgentsWithCategories,
    type Product,
} from "../../api/products";

export type ProductStatusFilter = "all" | "active" | "inactive" | "archived";

export type ProductFilters = {
    search: string;
    status: ProductStatusFilter;
    category: string;
};

export type CategoryFilters = {
    search: string;
    status: ProductStatusFilter;
};

export type ProductRow = {
    product: Product;
    category: Category | null;
    agents: Agente[];
};

export type CategoryRow = {
    category: Category;
    products: Product[];
    agents: Agente[];
    explicitAgents: number;
};

export type CatalogData = {
    products: Product[];
    categories: Category[];
    agents: Agente[] | null;
    loading: boolean;
    error: string | null;
    reload: (silent?: boolean) => Promise<void>;
    applyProduct: (product: Product) => void;
    removeProduct: (id: string) => void;
    applyCategory: (category: Category) => void;
    removeCategory: (id: string) => void;
    applyAgent: (agent: Agente) => void;
};

export function emptyProductFilters(advanced: boolean): ProductFilters {
    return { search: "", status: advanced ? "all" : "active", category: "all" };
}

export function emptyCategoryFilters(advanced: boolean): CategoryFilters {
    return { search: "", status: advanced ? "all" : "active" };
}

export function normalize(value: string): string {
    return value
        .normalize("NFD")
        .replace(/[\u0300-\u036f]/g, "")
        .toLocaleLowerCase();
}

export function formatBRL(cents: number): string {
    const signal = cents < 0 ? "-" : "";
    const absolute = Math.abs(Math.trunc(cents));
    const whole = Math.floor(absolute / 100)
        .toString()
        .replace(/\B(?=(\d{3})+(?!\d))/g, ".");
    return `${signal}R$ ${whole},${String(absolute % 100).padStart(2, "0")}`;
}

export function priceInput(cents: number): string {
    return (cents / 100).toFixed(2).replace(".", ",");
}

export function parsePrice(text: string): number | null {
    const clean = text.replace(/R\$/gi, "").replace(/\s/g, "");
    if (clean === "") return 0;
    let normal = clean;
    if (normal.includes(",")) {
        normal = normal.replace(/\./g, "").replace(",", ".");
    }
    if (!/^\d+(\.\d{1,2})?$/.test(normal)) return null;
    return Math.round(Number(normal) * 100);
}

export function productPrice(product: Product): string {
    const text = product.price_text.trim();
    return text === "" ? formatBRL(product.price_cents) : text;
}

export function shortId(id: string): string {
    return id.length <= 13 ? id : `${id.slice(0, 8)}…${id.slice(-4)}`;
}

export function agentShortName(name: string): string {
    const first = name.trim().split(/\s+/)[0];
    return first === undefined || first === "" ? name : first;
}

export function statusLabelKey(
    status: string,
): "catalog.statusActive" | "catalog.statusInactive" | "catalog.statusArchived" {
    if (status === "inactive") return "catalog.statusInactive";
    if (status === "archived") return "catalog.statusArchived";
    return "catalog.statusActive";
}

export function statusTone(status: string): "success" | "muted" {
    return status === "active" ? "success" : "muted";
}

export function agentOffersCategory(agent: Agente, categoryId: string): boolean {
    const linked = agent.product_category_ids ?? [];
    return linked.length === 0 || linked.includes(categoryId);
}

export function agentsForCategory(agents: Agente[], categoryId: string): Agente[] {
    return agents.filter(
        (agent) => agent.status === "active" && agentOffersCategory(agent, categoryId),
    );
}

export function agentsForProduct(agents: Agente[], product: Product): Agente[] {
    return agentsForCategory(agents, product.category_id);
}

export function explicitAgentCount(agents: Agente[], categoryId: string): number {
    return agents.filter((agent) =>
        (agent.product_category_ids ?? []).includes(categoryId),
    ).length;
}

export function productMatchesSearch(
    product: Product,
    categoryName: string,
    search: string,
): boolean {
    if (search.trim() === "") return true;
    const target = normalize(
        [
            product.name,
            product.slug,
            categoryName,
            ...(product.aliases ?? []),
            ...(product.tags ?? []),
        ].join(" "),
    );
    return target.includes(normalize(search.trim()));
}

export function categoryMatchesSearch(
    category: Category,
    products: Product[],
    search: string,
): boolean {
    if (search.trim() === "") return true;
    const target = normalize(
        [category.name, category.description, ...products.map((item) => item.name)].join(
            " ",
        ),
    );
    return target.includes(normalize(search.trim()));
}

export function visibleProducts(
    products: Product[],
    categories: Category[],
    filters: ProductFilters,
    advanced: boolean,
): Product[] {
    const names = new Map(categories.map((category) => [category.id, category.name]));
    return products.filter((product) => {
        if (!advanced && product.status === "archived") return false;
        if (filters.status !== "all" && product.status !== filters.status) return false;
        if (filters.category !== "all" && product.category_id !== filters.category) {
            return false;
        }
        return productMatchesSearch(
            product,
            names.get(product.category_id) ?? "",
            filters.search,
        );
    });
}

export function visibleCategories(
    categories: Category[],
    products: Product[],
    filters: CategoryFilters,
    advanced: boolean,
): Category[] {
    return categories.filter((category) => {
        if (!advanced && category.status === "archived") return false;
        if (filters.status !== "all" && category.status !== filters.status) return false;
        const own = products.filter((product) => product.category_id === category.id);
        return categoryMatchesSearch(category, own, filters.search);
    });
}

export function buildProductRows(
    products: Product[],
    categories: Category[],
    agents: Agente[] | null,
): ProductRow[] {
    const map = new Map(categories.map((category) => [category.id, category]));
    return products.map((product) => ({
        product,
        category: map.get(product.category_id) ?? null,
        agents: agents === null ? [] : agentsForProduct(agents, product),
    }));
}

export function buildCategoryRows(
    categories: Category[],
    products: Product[],
    agents: Agente[] | null,
): CategoryRow[] {
    return categories.map((category) => ({
        category,
        products: products.filter((product) => product.category_id === category.id),
        agents: agents === null ? [] : agentsForCategory(agents, category.id),
        explicitAgents: agents === null ? 0 : explicitAgentCount(agents, category.id),
    }));
}

export type LinkPlan =
    | { kind: "keep" }
    | { kind: "change"; ids: string[] }
    | { kind: "blocked" };

export function planCategoryLink(
    agent: Agente,
    categoryId: string,
    checked: boolean,
    allCategoryIds: string[],
): LinkPlan {
    const current = agent.product_category_ids ?? [];
    if (checked) {
        if (current.length === 0 || current.includes(categoryId)) {
            return { kind: "keep" };
        }
        return { kind: "change", ids: [...current, categoryId] };
    }
    if (current.length === 0) {
        const rest = allCategoryIds.filter((id) => id !== categoryId);
        return rest.length === 0 ? { kind: "blocked" } : { kind: "change", ids: rest };
    }
    if (!current.includes(categoryId)) return { kind: "keep" };
    const rest = current.filter((id) => id !== categoryId);
    return rest.length === 0 ? { kind: "blocked" } : { kind: "change", ids: rest };
}

export function useCatalogData(orgId: string): CatalogData {
    const [products, setProducts] = useState<Product[]>([]);
    const [categories, setCategories] = useState<Category[]>([]);
    const [agents, setAgents] = useState<Agente[] | null>(null);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<string | null>(null);
    const generation = useRef(0);

    const loadAgents = useCallback(async () => {
        try {
            const loaded = await loadAgentsWithCategories(orgId);
            setAgents(loaded);
        } catch {
            setAgents(null);
        }
    }, [orgId]);

    const reload = useCallback(
        async (silent = false) => {
            const current = generation.current + 1;
            generation.current = current;
            if (!silent) setLoading(true);
            setError(null);
            try {
                const [loadedProducts, loadedCategories] = await Promise.all([
                    listProducts(orgId),
                    listCategories(orgId),
                ]);
                if (generation.current !== current) return;
                setProducts(loadedProducts);
                setCategories(loadedCategories);
            } catch (failure) {
                if (generation.current !== current) return;
                setError(
                    failure instanceof Error && failure.message !== ""
                        ? failure.message
                        : "load failed",
                );
            } finally {
                if (generation.current === current) setLoading(false);
            }
            void loadAgents();
        },
        [orgId, loadAgents],
    );

    useEffect(() => {
        setProducts([]);
        setCategories([]);
        setAgents(null);
        void reload();
    }, [reload]);

    const applyProduct = useCallback((product: Product) => {
        setProducts((current) => {
            const exists = current.some((item) => item.id === product.id);
            return exists
                ? current.map((item) => (item.id === product.id ? product : item))
                : [...current, product];
        });
    }, []);

    const removeProduct = useCallback((id: string) => {
        setProducts((current) => current.filter((item) => item.id !== id));
    }, []);

    const applyCategory = useCallback((category: Category) => {
        setCategories((current) => {
            const exists = current.some((item) => item.id === category.id);
            return exists
                ? current.map((item) => (item.id === category.id ? category : item))
                : [...current, category];
        });
    }, []);

    const removeCategory = useCallback((id: string) => {
        setCategories((current) => current.filter((item) => item.id !== id));
    }, []);

    const applyAgent = useCallback((agent: Agente) => {
        setAgents((current) =>
            current === null
                ? current
                : current.map((item) => (item.id === agent.id ? agent : item)),
        );
    }, []);

    return {
        products,
        categories,
        agents,
        loading,
        error,
        reload,
        applyProduct,
        removeProduct,
        applyCategory,
        removeCategory,
        applyAgent,
    };
}

export type ProductCounts = {
    shown: number;
    total: number;
    active: boolean;
};

export function productCounts(
    products: Product[],
    filtered: Product[],
    filters: ProductFilters,
): ProductCounts {
    const total =
        filters.status === "all"
            ? products.length
            : products.filter((product) => product.status === filters.status).length;
    return {
        shown: filtered.length,
        total,
        active: filters.status === "active",
    };
}

export function categoryCounts(
    categories: Category[],
    filtered: Category[],
    filters: CategoryFilters,
): ProductCounts {
    const total =
        filters.status === "all"
            ? categories.length
            : categories.filter((category) => category.status === filters.status).length;
    return {
        shown: filtered.length,
        total,
        active: filters.status === "active",
    };
}
