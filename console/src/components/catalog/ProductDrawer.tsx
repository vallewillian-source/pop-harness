import { useEffect, useMemo, useState, type FormEvent } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaDrawer,
    SofaField,
    SofaInput,
    SofaSelect,
    SofaTextarea,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import {
    createProduct,
    getProduct,
    updateProduct,
    type Product,
    type ProductChange,
    type ProductStatus,
} from "../../api/products";
import type { Category } from "../../api/structure";
import type { Agent } from "../../api/agents";
import { useAffordance } from "../../assistant";
import { useI18n } from "../../i18n";
import {
    agentsForCategory,
    priceInput,
    formatBRL,
    parsePrice,
    shortId,
} from "./catalogData";

const NAME_LIMIT = 160;

type Errors = {
    category?: string;
    name?: string;
    price?: string;
};

type Source = {
    product: Product | null;
    duplicate: Product | null;
};

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

function listOf(value: string): string[] {
    return value
        .split(",")
        .map((item) => item.trim())
        .filter((item) => item !== "");
}

export type ProductDrawerProps = {
    orgId: string;
    open: boolean;
    product: Product | null;
    duplicate: Product | null;
    initialName?: string;
    categories: Category[];
    agents: Agent[] | null;
    advanced: boolean;
    onClose: () => void;
    onSaved: (product: Product) => void;
};

export function ProductDrawer({
    orgId,
    open,
    product,
    duplicate,
    initialName,
    categories,
    agents,
    advanced,
    onClose,
    onSaved,
}: ProductDrawerProps) {
    const { translate: t } = useI18n();
    const editing = product !== null;

    const [categoryId, setCategoryId] = useState("");
    const [name, setName] = useState("");
    const [description, setDescription] = useState("");
    const [price, setPrice] = useState("");
    const [unit, setUnit] = useState("");
    const [priceText, setPriceText] = useState("");
    const [includes, setIncludes] = useState("");
    const [excludes, setExcludes] = useState("");
    const [conditions, setConditions] = useState("");
    const [aliases, setAliases] = useState("");
    const [tags, setTags] = useState("");
    const [slug, setSlug] = useState("");
    const [status, setStatus] = useState<ProductStatus>("active");
    const [version, setVersion] = useState(0);
    const [errors, setErrors] = useState<Errors>({});
    const [general, setGeneral] = useState<string | null>(null);
    const [conflict, setConflict] = useState<string | null>(null);
    const [busy, setBusy] = useState(false);

    const fill = (source: Source) => {
        const value = source.product ?? source.duplicate;
        setCategoryId(value?.category_id ?? "");
        setName(
            value === null
                ? (initialName ?? "")
                : source.duplicate !== null
                  ? `${value.name} ${t("catalog.copySuffix")}`
                  : value.name,
        );
        setDescription(value?.description ?? "");
        setPrice(value === null ? "" : priceInput(value.price_cents));
        setUnit(value?.unit ?? "");
        setPriceText(value?.price_text ?? "");
        setIncludes(value?.includes ?? "");
        setExcludes(value?.excludes ?? "");
        setConditions(value?.conditions ?? "");
        setAliases((value?.aliases ?? []).join(", "));
        setTags((value?.tags ?? []).join(", "));
        setSlug(source.duplicate !== null ? "" : (value?.slug ?? ""));
        setStatus(source.duplicate !== null ? "active" : (value?.status ?? "active"));
        setVersion(value?.version ?? 0);
    };

    useEffect(() => {
        if (!open) return;
        fill({ product, duplicate });
        setErrors({});
        setGeneral(null);
        setConflict(null);
        setBusy(false);
    }, [open, product, duplicate, initialName]);

    const cents = parsePrice(price);
    const autoText = cents === null ? "—" : formatBRL(cents);
    const previewBase =
        advanced && priceText.trim() !== "" ? priceText.trim() : autoText;
    const unitPreview = unit.trim().replace(/^per\s+/i, "");
    const preview =
        previewBase === "—"
            ? t("catalog.previewEmpty")
            : unitPreview === ""
              ? previewBase
              : `${previewBase} / ${unitPreview}`;

    const categoryName =
        categories.find((category) => category.id === categoryId)?.name ?? "—";

    const offeredBy = useMemo(() => {
        if (agents === null || categoryId === "") return t("catalog.advancedNoAgents");
        const linked = agentsForCategory(agents, categoryId);
        return linked.length === 0
            ? t("catalog.advancedNoAgents")
            : linked.map((agent) => agent.name).join(", ");
    }, [agents, categoryId, t]);

    const showAdvanced = advanced;

    useAffordance({
        id: "products.name",
        kind: "text",
        label: t("catalog.fieldName"),
        value: name,
        visible: open,
        enabled: !busy,
        onChange: (value) => setName(String(value)),
    });

    useAffordance({
        id: "products.price",
        kind: "text",
        label: t("catalog.fieldPrice"),
        value: price,
        visible: open,
        enabled: !busy,
        onChange: (value) => setPrice(String(value)),
    });

    useAffordance({
        id: "products.sku",
        kind: "text",
        label: t("catalog.fieldSlug"),
        value: slug,
        visible: open && showAdvanced,
        enabled: !busy,
        onChange: (value) => setSlug(String(value)),
    });

    useAffordance({
        id: "products.active",
        kind: "toggle",
        label: t("catalog.statusActive"),
        value: status === "active",
        visible: open,
        enabled: !busy,
        onChange: (value) =>
            setStatus(value === true || value === "on" ? "active" : "inactive"),
    });

    useAffordance({
        id: "products.save",
        kind: "commit",
        label: editing ? t("catalog.saveChanges") : t("catalog.createProduct"),
        visible: open,
        enabled: !busy && name.trim() !== "" && cents !== null,
        summary: editing ? t("catalog.saveChanges") : t("catalog.createProduct"),
        commit: { risk: "R1", destructive: false },
    });

    function validate(): number | null {
        const found: Errors = {};
        if (categoryId === "") found.category = t("catalog.categoryRequired");
        if (name.trim() === "") {
            found.name = t("catalog.nameRequired");
        } else if (name.trim().length > NAME_LIMIT) {
            found.name = t("catalog.nameTooLong", { limit: NAME_LIMIT });
        }
        if (cents === null) found.price = t("catalog.priceInvalid");
        setErrors(found);
        return Object.keys(found).length === 0 ? cents : null;
    }

    async function reload() {
        if (product === null) return;
        try {
            const fresh = await getProduct(orgId, product.id);
            fill({ product: fresh, duplicate: null });
            setConflict(null);
        } catch {
            setConflict(t("catalog.conflictBody"));
        }
    }

    async function save(event?: FormEvent) {
        event?.preventDefault();
        if (busy) return;
        const value = validate();
        if (value === null) return;
        setGeneral(null);
        setConflict(null);
        setBusy(true);

        const oldAuto = product === null ? "" : formatBRL(product.price_cents);
        const customText =
            product !== null &&
            product.price_text.trim() !== "" &&
            product.price_text.trim() !== oldAuto;
        const priceChanged = product === null || value !== product.price_cents;
        let textToSend = "";
        if (advanced) {
            textToSend = priceText.trim();
        } else if (product === null) {
            textToSend = "";
        } else if (customText && !priceChanged) {
            textToSend = product.price_text;
        }

        const common = {
            category_id: categoryId,
            name: name.trim(),
            aliases: listOf(aliases),
            description,
            price_cents: value,
            price_text: textToSend,
            unit,
            includes,
            excludes,
            conditions,
            tags: listOf(tags),
        };

        try {
            if (product === null) {
                const created = await createProduct(orgId, {
                    ...common,
                    slug: advanced && slug.trim() !== "" ? slug.trim() : undefined,
                });
                onSaved(created);
                onClose();
                return;
            }
            const change: ProductChange = {
                ...common,
                status,
            };
            if (advanced && slug.trim() !== product.slug) {
                change.slug = slug.trim();
            }
            const saved = await updateProduct(orgId, product.id, version, change);
            onSaved(saved);
            onClose();
        } catch (failure) {
            if (failure instanceof ApiError && failure.status === 412) {
                const fresh = await getProduct(orgId, product?.id ?? "").catch(() => null);
                if (fresh !== null) {
                    setVersion(fresh.version);
                    setConflict(`${t("catalog.conflictBody")} v${fresh.version}.`);
                } else {
                    setConflict(t("catalog.conflictBody"));
                }
                return;
            }
            setGeneral(
                failure instanceof ApiError ? failure.message : t("catalog.saveFailed"),
            );
        } finally {
            setBusy(false);
        }
    }

    const title = editing
        ? showAdvanced
            ? t("catalog.productAdvancedTitle")
            : t("catalog.productEditTitle")
        : t("catalog.productNewTitle");

    return (
        <SofaDrawer
            open={open}
            onOpenChange={(next) => {
                if (!next && !busy) onClose();
            }}
            title={title}
            description={
                showAdvanced && editing
                    ? t("catalog.productAdvancedDescription")
                    : t("catalog.productNewDescription")
            }
            closeLabel={t("catalog.productClose")}
            size="lg"
            className="poph-cat-drawer"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={busy} onClick={onClose}>
                        {t("catalog.cancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        loading={busy}
                        onClick={() => void save()}
                    >
                        {editing ? t("catalog.saveChanges") : t("catalog.createProduct")}
                    </SofaButton>
                </>
            }
        >
            <form className="poph-cat-form" onSubmit={(event) => void save(event)} noValidate>
                {showAdvanced && editing && product !== null && (
                    <SofaBanner
                        tone="info"
                        title={t("catalog.advancedInfo", {
                            id: shortId(product.id),
                            version,
                            category: shortId(product.category_id),
                            agents: offeredBy,
                        })}
                    />
                )}
                {conflict !== null && (
                    <SofaBanner
                        tone="warn"
                        title={t("catalog.conflictTitle")}
                        action={
                            <SofaButton
                                variant="secondary"
                                size="sm"
                                onClick={() => void reload()}
                            >
                                {t("catalog.reload")}
                            </SofaButton>
                        }
                    >
                        {conflict}
                    </SofaBanner>
                )}
                {general !== null && (
                    <SofaBanner tone="danger" title={t("catalog.saveFailed")}>
                        {general}
                    </SofaBanner>
                )}

                <section className="poph-cat-form__section">
                    <h3 className="poph-cat-form__title">{t("catalog.sectionBasics")}</h3>
                    <div className="poph-cat-form__grid poph-cat-form__grid--2">
                        <SofaField
                            label={t("catalog.fieldCategory")}
                            error={errors.category}
                            required
                            htmlFor="poph-cat-produto-categoria"
                        >
                            {(control) => (
                                <SofaSelect
                                    {...withoutDescribedBy(control)}
                                    value={categoryId}
                                    onChange={(event) => setCategoryId(event.target.value)}
                                >
                                    <option value="">
                                        {t("catalog.categoryPlaceholder")}
                                    </option>
                                    {categories.map((category) => (
                                        <option key={category.id} value={category.id}>
                                            {category.name}
                                        </option>
                                    ))}
                                </SofaSelect>
                            )}
                        </SofaField>
                        <SofaField
                            label={t("catalog.fieldName")}
                            error={errors.name}
                            required
                            htmlFor="poph-cat-produto-nome"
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
                    </div>
                    <SofaField
                        label={t("catalog.fieldDescription")}
                        htmlFor="poph-cat-produto-descricao"
                    >
                        {(control) => (
                            <SofaTextarea
                                {...withoutDescribedBy(control)}
                                rows={2}
                                value={description}
                                onChange={(event) => setDescription(event.target.value)}
                            />
                        )}
                    </SofaField>
                </section>

                <section className="poph-cat-form__section">
                    <h3 className="poph-cat-form__title">{t("catalog.sectionPrice")}</h3>
                    <div className="poph-cat-form__grid poph-cat-form__grid--3">
                        <SofaField
                            label={t("catalog.fieldPrice")}
                            error={errors.price}
                            required
                            htmlFor="poph-cat-produto-preco"
                        >
                            {(control) => (
                                <SofaInput
                                    {...withoutDescribedBy(control)}
                                    value={price}
                                    inputMode="decimal"
                                    autoComplete="off"
                                    onChange={(event) => setPrice(event.target.value)}
                                />
                            )}
                        </SofaField>
                        <SofaField
                            label={t("catalog.fieldUnit")}
                            htmlFor="poph-cat-produto-unidade"
                        >
                            {(control) => (
                                <SofaInput
                                    {...withoutDescribedBy(control)}
                                    value={unit}
                                    placeholder={t("catalog.unitPlaceholder")}
                                    autoComplete="off"
                                    onChange={(event) => setUnit(event.target.value)}
                                />
                            )}
                        </SofaField>
                        <div className="poph-cat-preview">
                            <span className="poph-cat-preview__label">
                                {t("catalog.fieldPricePreview")}
                            </span>
                            <span className="poph-cat-preview__value">{preview}</span>
                        </div>
                    </div>
                    {advanced && (
                        <>
                            <div className="poph-cat-form__grid poph-cat-form__grid--2">
                                <SofaField
                                    label={t("catalog.fieldSlug")}
                                    hint={t("catalog.slugHint")}
                                    htmlFor="poph-cat-produto-slug"
                                >
                                    {(control) => (
                                        <SofaInput
                                            {...withoutDescribedBy(control)}
                                            value={slug}
                                            autoComplete="off"
                                            onChange={(event) => setSlug(event.target.value)}
                                        />
                                    )}
                                </SofaField>
                                <SofaField
                                    label={t("catalog.fieldPriceText")}
                                    hint={t("catalog.priceTextHint")}
                                    htmlFor="poph-cat-produto-preco-texto"
                                >
                                    {(control) => (
                                        <SofaInput
                                            {...withoutDescribedBy(control)}
                                            value={priceText}
                                            autoComplete="off"
                                            onChange={(event) =>
                                                setPriceText(event.target.value)
                                            }
                                        />
                                    )}
                                </SofaField>
                            </div>
                            <SofaField
                                label={t("catalog.fieldTags")}
                                htmlFor="poph-cat-produto-tags"
                            >
                                {(control) => (
                                    <SofaInput
                                        {...withoutDescribedBy(control)}
                                        value={tags}
                                        autoComplete="off"
                                        onChange={(event) => setTags(event.target.value)}
                                    />
                                )}
                            </SofaField>
                        </>
                    )}
                </section>

                <section className="poph-cat-form__section">
                    <h3 className="poph-cat-form__title">{t("catalog.sectionIncludes")}</h3>
                    <div className="poph-cat-form__grid poph-cat-form__grid--2">
                        <SofaField
                            label={t("catalog.fieldIncludes")}
                            htmlFor="poph-cat-produto-inclui"
                        >
                            {(control) => (
                                <SofaInput
                                    {...withoutDescribedBy(control)}
                                    value={includes}
                                    autoComplete="off"
                                    onChange={(event) => setIncludes(event.target.value)}
                                />
                            )}
                        </SofaField>
                        <SofaField
                            label={t("catalog.fieldExcludes")}
                            htmlFor="poph-cat-produto-exclui"
                        >
                            {(control) => (
                                <SofaInput
                                    {...withoutDescribedBy(control)}
                                    value={excludes}
                                    autoComplete="off"
                                    onChange={(event) => setExcludes(event.target.value)}
                                />
                            )}
                        </SofaField>
                    </div>
                    <SofaField
                        label={t("catalog.fieldConditions")}
                        htmlFor="poph-cat-produto-condicoes"
                    >
                        {(control) => (
                            <SofaInput
                                {...withoutDescribedBy(control)}
                                value={conditions}
                                autoComplete="off"
                                onChange={(event) => setConditions(event.target.value)}
                            />
                        )}
                    </SofaField>
                </section>

                <section className="poph-cat-form__section">
                    <h3 className="poph-cat-form__title">{t("catalog.sectionAliases")}</h3>
                    <div className="poph-cat-form__grid poph-cat-form__grid--2">
                        <SofaField
                            label={t("catalog.fieldAliases")}
                            htmlFor="poph-cat-produto-aliases"
                        >
                            {(control) => (
                                <SofaInput
                                    {...withoutDescribedBy(control)}
                                    value={aliases}
                                    autoComplete="off"
                                    onChange={(event) => setAliases(event.target.value)}
                                />
                            )}
                        </SofaField>
                        <SofaField
                            label={t("catalog.fieldStatus")}
                            htmlFor="poph-cat-produto-situacao"
                        >
                            {(control) => (
                                <SofaSelect
                                    {...withoutDescribedBy(control)}
                                    value={status}
                                    onChange={(event) =>
                                        setStatus(event.target.value as ProductStatus)
                                    }
                                >
                                    <option value="active">
                                        {t("catalog.statusActive")}
                                    </option>
                                    <option value="inactive">
                                        {t("catalog.statusInactive")}
                                    </option>
                                    {advanced && (
                                        <option value="archived">
                                            {t("catalog.statusArchived")}
                                        </option>
                                    )}
                                </SofaSelect>
                            )}
                        </SofaField>
                    </div>

                </section>

                {showAdvanced && editing && product !== null && (
                    <section className="poph-cat-form__section poph-cat-form__section--ids">
                        <h3 className="poph-cat-form__title">{t("catalog.advancedIdsTitle")}</h3>
                        <dl className="poph-cat-form__ids">
                            <div>
                                <dt>ID</dt>
                                <dd>{product.id}</dd>
                            </div>
                            <div>
                                <dt>{t("catalog.fieldCategory")}</dt>
                                <dd>
                                    {categoryName} · {product.category_id}
                                </dd>
                            </div>
                            <div>
                                <dt>Slug</dt>
                                <dd>{product.slug}</dd>
                            </div>
                            <div>
                                <dt>{t("catalog.columnVersion")}</dt>
                                <dd>v{version}</dd>
                            </div>
                        </dl>
                    </section>
                )}
            </form>
        </SofaDrawer>
    );
}
