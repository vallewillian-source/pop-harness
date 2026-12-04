
import { useEffect, useState, type FormEvent } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaField,
    SofaInput,
    SofaModal,
    SofaSelect,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError, type Org } from "../api/client";
import {
    updateOrg,
    withRetention,
    versionConflict,
    createOrg,
    getOrg,
    retentionDays,
} from "../api/orgs";
import { useI18n } from "../i18n";
import type { TranslationKey } from "../i18n/catalog";

const SLUG = /^[a-z0-9-]{3,64}$/;

const SITUATIONS: { value: string; label: TranslationKey }[] = [
    { value: "active", label: "orgs.statusActive" },
    { value: "inactive", label: "orgs.statusInactive" },
    { value: "archived", label: "orgs.statusArchived" },
];

export type ModalOrgProps = {
    opened: boolean;
    onClose: () => void;
    org: Org | null;
    onSave: (org: Org) => void;
};

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

const FIELDS_API: Record<string, keyof Errors> = {
    name: "name",
    slug: "slug",
    config: "retention",
    retention_days: "retention",
};

type Errors = {
    name?: string;
    slug?: string;
    retention?: string;
};

export function ModalOrg({ opened: isOpen, onClose, org, onSave }: ModalOrgProps) {
    const { translate: t } = useI18n();
    const editing = org !== null;
    const [name, setName] = useState("");
    const [slug, setSlug] = useState("");
    const [situation, setSituation] = useState("active");
    const [retention, setRetention] = useState("");
    const [version, setVersion] = useState(0);
    const [errors, setErrors] = useState<Errors>({});
    const [errorGeneral, setErrorGeneral] = useState<string | null>(null);
    const [conflict, setConflict] = useState<string | null>(null);
    const [sending, setSending] = useState(false);

    useEffect(() => {
        if (!isOpen) return;
        setName(org?.name ?? "");
        setSlug(org?.slug ?? "");
        setSituation(org?.status ?? "active");
        const days = org ? retentionDays(org) : undefined;
        setRetention(days === undefined ? "" : String(days));
        setVersion(org?.version ?? 0);
        setErrors({});
        setErrorGeneral(null);
        setConflict(null);
        setSending(false);
    }, [isOpen, org]);

    function validate(): Errors {
        const freshItems: Errors = {};
        if (!name.trim()) {
            freshItems.name = t("orgs.formNameRequired");
        } else if (name.trim().length > 120) {
            freshItems.name = t("orgs.formNameTooLong");
        }
        if (!editing && slug.trim() && !SLUG.test(slug.trim())) {
            freshItems.slug = t("orgs.formSlugInvalid");
        }
        if (retention.trim()) {
            const days = Number(retention);
            if (!Number.isInteger(days) || days < 0) {
                freshItems.retention = t("orgs.formRetentionInvalid");
            }
        }
        return freshItems;
    }

    function showErrorApi(failure: ApiError, create: boolean) {
        const details = failure.details as Record<string, unknown> | null | undefined;
        const field = typeof details?.["field"] === "string" ? details["field"] : undefined;
        if (failure.status === 409 || failure.code === "conflict") {
            if (create) {
                setErrors({ slug: t("orgs.formSlugTaken") });
            } else {
                setErrorGeneral(failure.message);
            }
            return;
        }
        const target = field ? FIELDS_API[field] : undefined;
        if (target) {
            setErrors({ [target]: failure.message });
            return;
        }
        setErrorGeneral(failure.message);
    }

    async function save(event?: FormEvent) {
        event?.preventDefault();
        const freshItems = validate();
        setErrors(freshItems);
        setErrorGeneral(null);
        setConflict(null);
        if (Object.keys(freshItems).length > 0) return;

        const days = retention.trim() ? Number(retention) : null;
        setSending(true);
        try {
            if (!org) {
                const config: Record<string, unknown> = {};
                if (days !== null) config["retention_days"] = days;
                const created = await createOrg({
                    name: name.trim(),
                    ...(slug.trim() ? { slug: slug.trim() } : {}),
                    config,
                });
                onSave(created);
                onClose();
                return;
            }

            const changed = await updateOrg(org.id, version, {
                name: name.trim(),
                status: situation,
                config: withRetention(org.config as Record<string, unknown>, days),
            });
            onSave(changed);
            onClose();
        } catch (failure) {
            const disputa = versionConflict(failure);
            if (disputa && org) {
                let versionCurrent = disputa.current;
                try {
                    const current = await getOrg(org.id);
                    versionCurrent = current.version;
                } catch {
                }
                if (typeof versionCurrent === "number") setVersion(versionCurrent);
                setConflict(
                    typeof versionCurrent === "number"
                        ? t("orgs.formConflictWithVersion", { version: versionCurrent })
                        : t("orgs.formConflictPlain"),
                );
                return;
            }
            if (failure instanceof ApiError) {
                showErrorApi(failure, !editing);
                return;
            }
            setErrorGeneral(t("orgs.formSaveUnexpected"));
        } finally {
            setSending(false);
        }
    }

    return (
        <SofaModal
            open={isOpen}
            onOpenChange={(fresh) => {
                if (!fresh && !sending) onClose();
            }}
            title={editing ? t("orgs.modalEditTitle") : t("orgs.modalCreateTitle")}
            description={
                editing
                    ? t("orgs.modalEditDescription", { name: org?.name ?? "" })
                    : t("orgs.tenantDescription")
            }
            closeLabel={t("orgs.modalClose")}
            size="md"
            id="poph-formulario-org"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={sending} onClick={onClose}>
                        {t("common.cancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        type="button"
                        onClick={() => void save()}
                        loading={sending}
                    >
                        {editing ? t("orgs.formSaveChanges") : t("orgs.formCreate")}
                    </SofaButton>
                </>
            }
        >
            <form
                id="poph-form-org"
                className="poph-stack"
                style={{ gap: "var(--pop-spacing-lg)" }}
                onSubmit={(event) => void save(event)}
                noValidate
            >
                {conflict && (
                    <SofaBanner tone="warn" title={t("orgs.formConflictTitle")}>
                        {conflict}
                    </SofaBanner>
                )}
                {errorGeneral && (
                    <SofaBanner tone="danger" title={t("orgs.formErrorTitle")}>
                        {errorGeneral}
                    </SofaBanner>
                )}

                <SofaField
                    label={t("orgs.formNameLabel")}
                    hint={t("orgs.formNameHint")}
                    error={errors.name}
                    required
                    htmlFor="poph-org-nome"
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
                    label={t("orgs.formSlugLabel")}
                    hint={editing ? t("orgs.formSlugHintLocked") : t("orgs.formSlugHintNew")}
                    error={errors.slug}
                    htmlFor="poph-org-slug"
                >
                    {(control) => (
                        <SofaInput
                            {...withoutDescribedBy(control)}
                            value={slug}
                            disabled={editing}
                            autoComplete="off"
                            spellCheck={false}
                            className="poph-mono-muted"
                            onChange={(event) => setSlug(event.target.value)}
                        />
                    )}
                </SofaField>

                {editing && (
                    <SofaField
                        label={t("orgs.formStatusLabel")}
                        hint={t("orgs.formStatusHint")}
                        htmlFor="poph-org-situacao"
                    >
                        {(control) => (
                            <SofaSelect
                                {...withoutDescribedBy(control)}
                                value={situation}
                                onChange={(event) => setSituation(event.target.value)}
                            >
                                {SITUATIONS.map((option) => (
                                    <option key={option.value} value={option.value}>
                                        {t(option.label)}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>
                )}

                <SofaField
                    label={t("orgs.formRetentionLabel")}
                    hint={t("orgs.formRetentionHint")}
                    error={errors.retention}
                    htmlFor="poph-org-retencao"
                >
                    {(control) => (
                        <SofaInput
                            {...withoutDescribedBy(control)}
                            type="number"
                            min={0}
                            step={1}
                            inputMode="numeric"
                            value={retention}
                            onChange={(event) => setRetention(event.target.value)}
                        />
                    )}
                </SofaField>
            </form>
        </SofaModal>
    );
}
