
import { useEffect, useState, type FormEvent } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaField,
    SofaInput,
    SofaModal,
    SofaSelect,
    SofaTextarea,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../api/client";
import type { Category } from "../api/structure";
import { useI18n } from "../i18n";
import {
    updateProduct,
    createProduct,
    getProduct,
    type ProductChange,
    type Product,
    type ProductStatus,
} from "../api/products";

export const LIMIT_NAME_PRODUCT = 160;

const SITUATIONS: { value: ProductStatus; key: "products.statusActive" | "products.statusInactive" | "products.statusArchived" }[] = [
    { value: "active", key: "products.statusActive" },
    { value: "inactive", key: "products.statusInactive" },
    { value: "archived", key: "products.statusArchived" },
];

export function centsOf(text: string): number | null {
    const clean = text.replace(/R\$/gi, "").replace(/\s/g, "");
    if (clean === "") return 0;
    let normal = clean;
    if (normal.includes(",")) {
        normal = normal.replace(/\./g, "").replace(",", ".");
    }
    if (!/^\d+(\.\d{1,2})?$/.test(normal)) return null;
    return Math.round(Number(normal) * 100);
}

export function brlOf(cents: number): string {
    return (cents / 100).toFixed(2).replace(".", ",");
}

export function formatBRL(cents: number): string {
    const signal = cents < 0 ? "-" : "";
    const absoluto = Math.abs(Math.trunc(cents));
    const brl = Math.floor(absoluto / 100)
        .toString()
        .replace(/\B(?=(\d{3})+(?!\d))/g, ".");
    return `${signal}R$ ${brl},${String(absoluto % 100).padStart(2, "0")}`;
}

export function listOf(text: string): string[] {
    return text
        .split(",")
        .map((item) => item.trim())
        .filter((item) => item.length > 0);
}

type Errors = {
    category?: string;
    name?: string;
    slug?: string;
    price?: string;
    priceText?: string;
    aliases?: string;
    tags?: string;
    unit?: string;
    description?: string;
    includes?: string;
    excludes?: string;
    conditions?: string;
    situation?: string;
};

const FIELDS_API: Record<string, keyof Errors> = {
    category_id: "category",
    name: "name",
    slug: "slug",
    price_cents: "price",
    price: "price",
    price_text: "priceText",
    aliases: "aliases",
    tags: "tags",
    unit: "unit",
    description: "description",
    includes: "includes",
    excludes: "excludes",
    conditions: "conditions",
    status: "situation",
};

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

export type ModalProductProps = {
    org: string;
    opened: boolean;
    onClose: () => void;
    product: Product | null;
    categories: Category[];
    onSave: (product: Product) => void;
};

export function ModalProduct({
    org,
    opened: isOpen,
    onClose,
    product,
    categories,
    onSave,
}: ModalProductProps) {
    const { translate } = useI18n();
    const editing = product !== null;
    const [category, setCategory] = useState("");
    const [name, setName] = useState("");
    const [slug, setSlug] = useState("");
    const [aliases, setAliases] = useState("");
    const [price, setPrice] = useState("");
    const [textClient, setTextClient] = useState("");
    const [textChanged, setTextChanged] = useState(false);
    const [base, setBase] = useState<Product | null>(product);
    const [unit, setUnit] = useState("");
    const [description, setDescription] = useState("");
    const [includes, setIncludes] = useState("");
    const [excludes, setExcludes] = useState("");
    const [conditions, setConditions] = useState("");
    const [tags, setTags] = useState("");
    const [situation, setSituation] = useState<ProductStatus>("active");
    const [version, setVersion] = useState(0);
    const [errors, setErrors] = useState<Errors>({});
    const [errorGeneral, setErrorGeneral] = useState<string | null>(null);
    const [conflict, setConflict] = useState<string | null>(null);
    const [sending, setSending] = useState(false);

    useEffect(() => {
        if (!isOpen) return;
        setCategory(product?.category_id ?? "");
        setName(product?.name ?? "");
        setSlug(product?.slug ?? "");
        setAliases((product?.aliases ?? []).join(", "));
        setPrice(product ? brlOf(product.price_cents) : "");
        setTextClient("");
        setTextChanged(false);
        setBase(product);
        setUnit(product?.unit ?? "");
        setDescription(product?.description ?? "");
        setIncludes(product?.includes ?? "");
        setExcludes(product?.excludes ?? "");
        setConditions(product?.conditions ?? "");
        setTags((product?.tags ?? []).join(", "));
        setSituation(product?.status ?? "active");
        setVersion(product?.version ?? 0);
        setErrors({});
        setErrorGeneral(null);
        setConflict(null);
        setSending(false);
    }, [isOpen, product]);

    const centsCurrent = centsOf(price);
    const priceChanged =
        base !== null && centsCurrent !== null && centsCurrent !== base.price_cents;

    function textToSend(): string | undefined {
        if (textChanged) return textClient.trim();
        if (base === null) return "";
        if (priceChanged) return "";
        return undefined;
    }

    function textClientNow(): string {
        if (centsCurrent === null) return "—";
        const calculado = formatBRL(centsCurrent);
        if (textChanged) return textClient.trim() || calculado;
        if (base !== null && !priceChanged && base.price_text.trim() !== "") {
            return base.price_text;
        }
        return calculado;
    }

    function validate(): { errors: Errors; cents: number } {
        const freshItems: Errors = {};
        if (!category) {
            freshItems.category = translate("products.validationCategoryRequired");
        }
        if (!name.trim()) {
            freshItems.name = translate("products.validationNameRequired");
        } else if (name.trim().length > LIMIT_NAME_PRODUCT) {
            freshItems.name = translate("products.validationNameMaxLength", { limit: LIMIT_NAME_PRODUCT });
        }
        const cents = centsOf(price);
        if (cents === null) {
            freshItems.price = translate("products.validationPriceFormat");
        }
        return { errors: freshItems, cents: cents ?? 0 };
    }

    function showErrorApi(failure: ApiError) {
        const details = failure.details as Record<string, unknown> | null | undefined;
        const field = typeof details?.["field"] === "string" ? details["field"] : undefined;
        const reason =
            typeof details?.["reason"] === "string" ? details["reason"] : failure.message;
        const target = field ? FIELDS_API[field] : undefined;
        if (target) {
            setErrors({ [target]: reason });
            return;
        }
        setErrorGeneral(failure.message);
    }

    async function save(event?: FormEvent) {
        event?.preventDefault();
        const { errors: freshItems, cents } = validate();
        setErrors(freshItems);
        setErrorGeneral(null);
        setConflict(null);
        if (Object.keys(freshItems).length > 0) return;

        const common = {
            category_id: category,
            name: name.trim(),
            aliases: listOf(aliases),
            description: description,
            price_cents: cents,
            unit,
            includes,
            excludes: excludes,
            conditions,
            tags: listOf(tags),
        };
        const sendText = textToSend();

        setSending(true);
        try {
            if (!product) {
                const created = await createProduct(org, {
                    ...common,
                    price_text: sendText ?? "",
                    slug: slug.trim() || undefined,
                });
                onSave(created);
                onClose();
                return;
            }

            const change: ProductChange = { ...common, status: situation };
            if (sendText !== undefined) {
                change.price_text = sendText;
            }
            if (slug.trim() !== product.slug) {
                change.slug = slug.trim();
            }
            const changed = await updateProduct(org, product.id, version, change);
            onSave(changed);
            onClose();
        } catch (failure) {
            if (failure instanceof ApiError && failure.status === 412 && product) {
                let versionCurrent: number | undefined;
                try {
                    const current = await getProduct(org, product.id);
                    versionCurrent = current.version;
                    setBase(current);
                } catch {
                }
                if (typeof versionCurrent === "number") setVersion(versionCurrent);
                const versionText =
                    typeof versionCurrent === "number"
                        ? translate("products.conflictVersionSuffix", { version: versionCurrent })
                        : "";
                setConflict(translate("products.conflictMessage", { version: versionText }));
                return;
            }
            if (failure instanceof ApiError) {
                showErrorApi(failure);
                return;
            }
            setErrorGeneral(translate("products.unexpectedSaveError"));
        } finally {
            setSending(false);
        }
    }

    const withoutCategories = categories.length === 0;
    const title = editing ? translate("products.modalTitleEdit") : translate("products.modalTitleNew");

    const calculado = centsCurrent === null ? null : formatBRL(centsCurrent);
    const preview = textClientNow();
    const hasTextOwn = calculado !== null && preview !== calculado;
    const helpPriceClient =
        `${translate("products.pricePreviewPrefix", { preview })} ` +
        (!textChanged && priceChanged
            ? translate("products.pricePreviewChangedHint")
            : translate("products.pricePreviewDefaultHint"));

    return (
        <SofaModal
            open={isOpen}
            onOpenChange={(fresh) => {
                if (!fresh && !sending) onClose();
            }}
            title={title}
            description={
                editing
                    ? translate("products.modalDescriptionEdit", { name: product?.name ?? "" })
                    : translate("products.modalDescriptionNew")
            }
            closeLabel={translate("products.modalClose")}
            size="lg"
            id="poph-formulario-produto"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={sending} onClick={onClose}>
                        {translate("products.cancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        type="button"
                        disabled={withoutCategories}
                        onClick={() => void save()}
                        loading={sending}
                    >
                        {editing ? translate("products.saveChanges") : translate("products.createProduct")}
                    </SofaButton>
                </>
            }
        >
            <form
                id="poph-form-produto"
                className="poph-stack"
                style={{ gap: "var(--pop-spacing-lg)" }}
                onSubmit={(event) => void save(event)}
                noValidate
            >
                {conflict && (
                    <SofaBanner tone="warn" title={translate("products.bannerOutdatedTitle")}>
                        {conflict}
                    </SofaBanner>
                )}
                {errorGeneral && (
                    <SofaBanner tone="danger" title={translate("products.bannerSaveErrorTitle")}>
                        {errorGeneral}
                    </SofaBanner>
                )}
                {withoutCategories && (
                    <SofaBanner tone="info" title={translate("products.bannerNoCategoriesTitle")}>
                        {translate("products.bannerNoCategoriesBody")}
                    </SofaBanner>
                )}

                <SofaField
                    label={translate("products.fieldCategoryLabel")}
                    hint={translate("products.fieldCategoryHint")}
                    error={errors.category}
                    required
                    htmlFor="poph-produto-categoria"
                >
                    {(control) => (
                        <SofaSelect
                            {...withoutDescribedBy(control)}
                            value={category}
                            onChange={(event) => setCategory(event.target.value)}
                        >
                            <option value="">{translate("products.fieldCategoryPlaceholder")}</option>
                            {categories.map((item) => (
                                <option key={item.id} value={item.id}>
                                    {item.name}
                                </option>
                            ))}
                        </SofaSelect>
                    )}
                </SofaField>

                <SofaField
                    label={translate("products.fieldNameLabel")}
                    hint={translate("products.fieldNameHint", { limit: LIMIT_NAME_PRODUCT })}
                    error={errors.name}
                    required
                    htmlFor="poph-produto-nome"
                >
                    {(control) => (
                        <SofaInput
                            {...withoutDescribedBy(control)}
                            value={name}
                            autoComplete="off"
                            onChange={(event) => setName(event.target.value)}
                        />
                    )}
                </SofaField>

                <SofaField
                    label={translate("products.fieldSlugLabel")}
                    hint={translate("products.fieldSlugHint")}
                    error={errors.slug}
                    htmlFor="poph-produto-slug"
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
                    label={translate("products.fieldAliasesLabel")}
                    hint={translate("products.fieldAliasesHint")}
                    error={errors.aliases}
                    htmlFor="poph-produto-aliases"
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

                <div className="poph-two-columns">
                    <SofaField
                        label={translate("products.fieldPriceLabel")}
                        hint={translate("products.fieldPriceHint")}
                        error={errors.price}
                        htmlFor="poph-produto-preco"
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
                        label={translate("products.fieldPriceTextLabel")}
                        hint={helpPriceClient}
                        error={errors.priceText}
                        htmlFor="poph-produto-preco-texto"
                    >
                        {(control) => (
                            <SofaInput
                                {...withoutDescribedBy(control)}
                                value={textClient}
                                autoComplete="off"
                                onChange={(event) => {
                                    setTextChanged(true);
                                    setTextClient(event.target.value);
                                }}
                            />
                        )}
                    </SofaField>
                </div>
                {hasTextOwn && (
                    <div>
                        <SofaButton
                            variant="subtle"
                            size="sm"
                            type="button"
                            disabled={sending}
                            onClick={() => {
                                setTextChanged(true);
                                setTextClient("");
                            }}
                        >
                            {translate("products.resetPriceText")}
                        </SofaButton>
                    </div>
                )}

                <SofaField
                    label={translate("products.fieldUnitLabel")}
                    hint={translate("products.fieldUnitHint")}
                    error={errors.unit}
                    htmlFor="poph-produto-unidade"
                >
                    {(control) => (
                        <SofaInput
                            {...withoutDescribedBy(control)}
                            value={unit}
                            autoComplete="off"
                            onChange={(event) => setUnit(event.target.value)}
                        />
                    )}
                </SofaField>

                <SofaField
                    label={translate("products.fieldDescriptionLabel")}
                    error={errors.description}
                    htmlFor="poph-produto-descricao"
                >
                    {(control) => (
                        <SofaTextarea
                            {...withoutDescribedBy(control)}
                            value={description}
                            rows={2}
                            onChange={(event) => setDescription(event.target.value)}
                        />
                    )}
                </SofaField>

                <div className="poph-two-columns">
                    <SofaField label={translate("products.fieldIncludesLabel")} error={errors.includes} htmlFor="poph-produto-inclui">
                        {(control) => (
                            <SofaTextarea
                                {...withoutDescribedBy(control)}
                                value={includes}
                                rows={2}
                                onChange={(event) => setIncludes(event.target.value)}
                            />
                        )}
                    </SofaField>
                    <SofaField label={translate("products.fieldExcludesLabel")} error={errors.excludes} htmlFor="poph-produto-exclui">
                        {(control) => (
                            <SofaTextarea
                                {...withoutDescribedBy(control)}
                                value={excludes}
                                rows={2}
                                onChange={(event) => setExcludes(event.target.value)}
                            />
                        )}
                    </SofaField>
                </div>

                <SofaField
                    label={translate("products.fieldConditionsLabel")}
                    hint={translate("products.fieldConditionsHint")}
                    error={errors.conditions}
                    htmlFor="poph-produto-condicoes"
                >
                    {(control) => (
                        <SofaTextarea
                            {...withoutDescribedBy(control)}
                            value={conditions}
                            rows={2}
                            onChange={(event) => setConditions(event.target.value)}
                        />
                    )}
                </SofaField>

                <SofaField
                    label={translate("products.fieldTagsLabel")}
                    hint={translate("products.fieldTagsHint")}
                    error={errors.tags}
                    htmlFor="poph-produto-etiquetas"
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

                {editing && (
                    <SofaField
                        label={translate("products.fieldStatusLabel")}
                        hint={translate("products.fieldStatusHint")}
                        error={errors.situation}
                        htmlFor="poph-produto-situacao"
                    >
                        {(control) => (
                            <SofaSelect
                                {...withoutDescribedBy(control)}
                                value={situation}
                                onChange={(event) =>
                                    setSituation(event.target.value as ProductStatus)
                                }
                            >
                                {SITUATIONS.map((option) => (
                                    <option key={option.value} value={option.value}>
                                        {translate(option.key)}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>
                )}
            </form>
        </SofaModal>
    );
}
