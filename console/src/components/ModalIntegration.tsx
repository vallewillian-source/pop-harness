
import { useCallback, useEffect, useState, type FormEvent } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaField,
    SofaInput,
    SofaModal,
    SofaSelect,
    SofaSkeleton,
    SofaStatusIndicator,
    type SofaFieldControlProps,
    type SofaStatusTone,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../api/client";
import {
    KIND_WHATSAPP,
    LIMIT_KIND,
    INTEGRATION_STATUSES,
    updateIntegration,
    createIntegration,
    getIntegration,
    getManifest,
    connectionLabel,
    noManifestForType,
    validateIntegration,
    type IntegrationData,
    type Integration,
    type PluginManifest,
    type IntegrationStatus,
} from "../api/integrations";
import {
    FormSchema,
    fieldsSchema,
    validateValuesSchema,
    valuesIntegration,
    valuesConfiguration,
    valuesSecrets,
    type ValuesSchema,
} from "../components/FormSchema";
import { useI18n } from "../i18n";
import type { TranslationKey } from "../i18n/catalog";

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

const FIELDS_API: Record<string, string> = {
    kind: "kind",
    status: "situation",
};

export function fieldErrorApi(field: string): string | null {
    const direct = FIELDS_API[field];
    if (direct) return direct;
    for (const prefix of ["config_json.", "secrets."]) {
        if (field.startsWith(prefix)) {
            const rest = field.slice(prefix.length);
            return rest.split(".")[0] || null;
        }
    }
    return null;
}

export function stateInitialSecrets(integration: Integration | null): string[] | null {
    if (!integration) return [];
    const filled = integration["secrets_filled"];
    if (Array.isArray(filled)) return filled;
    if (filled === null) return null;
    return integration["has_secret"] ? null : [];
}

function toneConnection(state: string): SofaStatusTone {
    switch (state) {
        case "connected":
            return "success";
        case "awaiting_scan":
            return "attention";
        case "disconnected":
            return "danger";
        default:
            return "muted";
    }
}

type StateManifest =
    | { situation: "ocioso" }
    | { situation: "carregando" }
    | { situation: "pronto"; manifest: PluginManifest }
    | { situation: "without_form" }
    | { situation: "failure"; message: string; messageKey?: TranslationKey; code?: string; tipKey?: TranslationKey };

const MANIFEST_TIP_KEYS: Record<string, TranslationKey> = {
    manifest_unavailable: "integrations.manifestTipUnavailable",
    network: "integrations.manifestTipNetwork",
    not_found: "integrations.manifestTipNotFound",
};

export function configurationSend(
    manifest: PluginManifest,
    values: ValuesSchema,
    stored: Record<string, unknown> | null | undefined,
): Record<string, unknown> {
    const sent: Record<string, unknown> = { ...(stored ?? {}) };
    const editaveis = valuesConfiguration(manifest.configuration, values);
    for (const field of fieldsSchema(manifest.configuration, null)) {
        if (field.secret) continue;
        const desenhado =
            field.property.enum !== undefined ||
            field.property.type === "string" ||
            field.property.type === "number" ||
            field.property.type === "integer" ||
            field.property.type === "boolean";
        if (!desenhado) continue;
        if (field.name in editaveis) {
            sent[field.name] = editaveis[field.name];
        } else {
            delete sent[field.name];
        }
    }
    return sent;
}

export type ModalIntegrationProps = {
    org: string;
    agent: string;
    opened: boolean;
    onClose: () => void;
    integration: Integration | null;
    onSave: (integration: Integration) => void;
};

export function ModalIntegration({
    org,
    agent,
    opened: isOpen,
    onClose,
    integration,
    onSave,
}: ModalIntegrationProps) {
    const { translate: t } = useI18n();
    const editing = integration !== null;
    const [kind, setKind] = useState("");
    const [situation, setSituation] = useState<IntegrationStatus>("active");
    const [version, setVersion] = useState(0);
    const [errors, setErrors] = useState<Record<string, string>>({});
    const [errorGeneral, setErrorGeneral] = useState<string | null>(null);
    const [conflict, setConflict] = useState<string | null>(null);
    const [sending, setSending] = useState(false);

    const [manifest, setManifest] = useState<StateManifest>({ situation: "ocioso" });
    const [values, setValues] = useState<ValuesSchema>({});
    const [kindValues, setKindValues] = useState<string | null>(null);
    const [secretsRemoved, setSecretsRemoved] = useState<string[]>([]);
    const [secretsFilled, setSecretsFilled] = useState<string[] | null>([]);

    useEffect(() => {
        if (!isOpen) return;
        setKind(integration?.kind ?? "");
        setSituation((integration?.status as IntegrationStatus | undefined) ?? "active");
        setVersion(integration?.version ?? 0);
        setErrors({});
        setErrorGeneral(null);
        setConflict(null);
        setSending(false);
        setManifest({ situation: "ocioso" });
        setValues({});
        setKindValues(null);
        setSecretsRemoved([]);
        setSecretsFilled(stateInitialSecrets(integration));
    }, [isOpen, integration]);

    useEffect(() => {
        if (!isOpen) return;
        const resolvedKind = (editing ? (integration?.kind ?? "") : kind).trim();
        if (resolvedKind === "") {
            setManifest({ situation: "ocioso" });
            return;
        }
        let cancelled = false;
        const temporizador = setTimeout(
            () => {
                setManifest({ situation: "carregando" });
                getManifest(org, resolvedKind)
                    .then((read) => {
                        if (cancelled) return;
                        if (
                            !read ||
                            typeof read.configuration !== "object" ||
                            read.configuration === null
                        ) {
                            setManifest({
                                situation: "failure",
                                message: "",
                                messageKey: "integrations.manifestInvalidError",
                                code: "manifesto_invalido",
                            });
                            return;
                        }
                        setManifest({ situation: "pronto", manifest: read });
                        setValues(
                            valuesIntegration(
                                read.configuration,
                                read.secrets ?? null,
                                editing ? integration?.configuration : null,
                            ),
                        );
                        setKindValues(kind);
                    })
                    .catch((failure: unknown) => {
                        if (cancelled) return;
                        if (noManifestForType(failure)) {
                            setManifest({ situation: "without_form" });
                            return;
                        }
                        if (failure instanceof ApiError) {
                            setManifest({
                                situation: "failure",
                                message: failure.message,
                                code: failure.code,
                                tipKey: MANIFEST_TIP_KEYS[failure.code],
                            });
                            return;
                        }
                        setManifest({
                            situation: "failure",
                            message: failure instanceof Error ? failure.message : "",
                            messageKey:
                                failure instanceof Error ? undefined : "integrations.manifestReadError",
                        });
                    });
            },
            editing ? 0 : 400,
        );
        return () => {
            cancelled = true;
            clearTimeout(temporizador);
        };
    }, [isOpen, kind, editing, integration, org]);

    useEffect(() => {
        if (manifest.situation !== "pronto") return;
        const resolvedKind = manifest.manifest.kind || (editing ? (integration?.kind ?? "") : kind);
        if (kindValues === resolvedKind) return;
        setValues(
            valuesIntegration(
                manifest.manifest.configuration,
                manifest.manifest.secrets ?? null,
                editing ? integration?.configuration : null,
            ),
        );
        setKindValues(resolvedKind);
    }, [manifest, kindValues, editing, integration, kind]);

    function showErrorApi(failure: ApiError) {
        const details = failure.details as Record<string, unknown> | null | undefined;
        const field = typeof details?.["field"] === "string" ? details["field"] : undefined;
        const reason =
            typeof details?.["reason"] === "string" ? details["reason"] : failure.message;
        const target = field ? fieldErrorApi(field) : null;
        if (target) {
            setErrors({ [target]: reason });
            return;
        }
        setErrorGeneral(failure.message);
    }

    const toggleRemoval = useCallback((name: string, remove: boolean) => {
        setSecretsRemoved((current) =>
            remove ? [...new Set([...current, name])] : current.filter((item) => item !== name),
        );
    }, []);

    async function save(event?: FormEvent) {
        event?.preventDefault();
        const freshItems = validateIntegration({ kind, situation, editing: editing });

        if (manifest.situation === "carregando") {
            setErrorGeneral(t("integrations.manifestLoadingSaveError"));
            return;
        }
        const ready = manifest.situation === "pronto" ? manifest.manifest : null;
        if (ready) {
            Object.assign(
                freshItems,
                validateValuesSchema(
                    ready.configuration,
                    ready.secrets ?? null,
                    values,
                    { filled: secretsFilled, removed: secretsRemoved },
                ),
            );
        }
        setErrors(freshItems);
        setErrorGeneral(null);
        setConflict(null);
        if (Object.keys(freshItems).length > 0) return;

        const data: IntegrationData = { status: situation };
        if (ready) {
            data.configuration = configurationSend(
                ready,
                values,
                editing ? integration?.configuration : null,
            );
            const secrets = valuesSecrets(
                ready.secrets ?? null,
                values,
                secretsRemoved,
            );
            if (Object.keys(secrets).length > 0) data.secrets = secrets;
        }

        setSending(true);
        try {
            if (!integration) {
                const created = await createIntegration(org, agent, kind.trim(), data);
                onSave(created);
                onClose();
                return;
            }
            const changed = await updateIntegration(
                org,
                agent,
                integration.id,
                version,
                data,
            );
            onSave(changed);
            onClose();
        } catch (failure) {
            if (failure instanceof ApiError && failure.status === 412 && integration) {
                let versionCurrent: number | undefined;
                try {
                    const current = await getIntegration(org, agent, integration.id);
                    versionCurrent = current.version;
                    setSecretsFilled(stateInitialSecrets(current));
                } catch {
                }
                if (typeof versionCurrent === "number") setVersion(versionCurrent);
                setConflict(
                    t("integrations.modalConflict", {
                        versionSuffix:
                            typeof versionCurrent === "number"
                                ? t("integrations.modalConflictVersionSuffix", {
                                      version: versionCurrent,
                                  })
                                : "",
                    }),
                );
                return;
            }
            if (failure instanceof ApiError) {
                showErrorApi(failure);
                return;
            }
            setErrorGeneral(t("integrations.modalUnexpectedSaveError"));
        } finally {
            setSending(false);
        }
    }

    const title = editing ? t("integrations.modalTitleEdit") : t("integrations.modalTitleNew");
    const blockedByManifest = manifest.situation === "failure";
    const withoutConfiguration = manifest.situation === "without_form";

    return (
        <SofaModal
            open={isOpen}
            onOpenChange={(fresh) => {
                if (!fresh && !sending) onClose();
            }}
            title={title}
            description={
                editing
                    ? t("integrations.modalDescriptionEdit")
                    : t("integrations.modalDescriptionNew")
            }
            closeLabel={t("integrations.modalCloseLabel")}
            id="poph-formulario-integracao"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={sending} onClick={onClose}>
                        {t("integrations.modalCancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        type="button"
                        onClick={() => void save()}
                        loading={sending}
                        disabled={blockedByManifest}
                    >
                        {editing ? t("integrations.modalSaveChanges") : t("integrations.modalCreate")}
                    </SofaButton>
                </>
            }
        >
            <form
                id="poph-form-integracao"
                className="poph-stack"
                style={{ gap: "var(--pop-spacing-lg)" }}
                onSubmit={(event) => void save(event)}
                noValidate
            >
                {conflict && (
                    <SofaBanner tone="warn" title={t("integrations.bannerOutdatedTitle")}>
                        {conflict}
                    </SofaBanner>
                )}
                {errorGeneral && (
                    <SofaBanner tone="danger" title={t("integrations.bannerSaveErrorTitle")}>
                        {errorGeneral}
                    </SofaBanner>
                )}

                <SofaField
                    label={t("integrations.fieldKindLabel")}
                    hint={t("integrations.fieldKindHint", {
                        whatsapp: KIND_WHATSAPP,
                        max: LIMIT_KIND,
                    })}
                    error={errors["kind"]}
                    required
                    htmlFor="poph-integracao-kind"
                >
                    {(control) => (
                        <SofaInput
                            {...withoutDescribedBy(control)}
                            value={kind}
                            autoComplete="off"
                            disabled={editing}
                            onChange={(event) => setKind(event.target.value)}
                        />
                    )}
                </SofaField>

                {editing && integration && (
                    <div className="poph-stack" style={{ gap: 4 }}>
                        <span className="poph-mono-muted">
                            {t("integrations.connectionStateLabel")}
                        </span>
                        <div>
                            <SofaStatusIndicator tone={toneConnection(integration.connection_state)}>
                                {connectionLabel(integration.connection_state)}
                            </SofaStatusIndicator>
                        </div>
                    </div>
                )}

                {manifest.situation === "carregando" && (
                    <div className="poph-stack" style={{ gap: 4 }} role="status">
                        <span className="poph-mono-muted">
                            {t("integrations.manifestLoadingText")}
                        </span>
                        <SofaSkeleton lines={3} />
                    </div>
                )}

                {manifest.situation === "pronto" && (
                    <div className="poph-stack" style={{ gap: "var(--pop-spacing-sm, 8px)" }}>
                        <span className="poph-mono-muted">
                            {t("integrations.pluginConfigHeader", {
                                name: manifest.manifest.name,
                                version: manifest.manifest.version,
                            })}
                        </span>
                        <FormSchema
                            configuration={manifest.manifest.configuration}
                            secrets={manifest.manifest.secrets ?? null}
                            values={values}
                            onChange={(name, value) =>
                                setValues((current) => ({ ...current, [name]: value }))
                            }
                            errors={errors}
                            idPrefix="poph-integracao"
                            secretsState={{
                                filled: secretsFilled,
                                removed: secretsRemoved,
                            }}
                            onToggleRemoval={toggleRemoval}
                        />
                    </div>
                )}

                {withoutConfiguration && (
                    <SofaBanner tone="info" title={t("integrations.noManifestTitle")}>
                        {t("integrations.noManifestDescription", { kind: kind.trim() })}
                    </SofaBanner>
                )}

                {manifest.situation === "failure" && (
                    <SofaBanner tone="danger" title={t("integrations.manifestErrorTitle")}>
                        {manifest.messageKey ? t(manifest.messageKey) : manifest.message}
                        {manifest.tipKey ? ` ${t(manifest.tipKey)}` : ""}
                        {manifest.code ? (
                            <span className="poph-mono-muted">
                                {t("integrations.manifestErrorCode", { code: manifest.code })}
                            </span>
                        ) : null}
                    </SofaBanner>
                )}

                <SofaField
                    label={t("integrations.fieldStatusLabel")}
                    hint={t("integrations.fieldStatusHint")}
                    error={errors["situation"]}
                    required
                    htmlFor="poph-integracao-situacao"
                >
                    {(control) => (
                        <SofaSelect
                            {...withoutDescribedBy(control)}
                            value={situation}
                            onChange={(event) =>
                                setSituation(event.target.value as IntegrationStatus)
                            }
                        >
                            {INTEGRATION_STATUSES.map((option) => (
                                <option key={option.value} value={option.value}>
                                    {option.label}
                                </option>
                            ))}
                        </SofaSelect>
                    )}
                </SofaField>

                {secretsFilled === null && integration?.["has_secret"] !== false && (
                    <p className="poph-mono-muted" style={{ margin: 0 }}>
                        {t("integrations.unreadableSecretsNote")}
                    </p>
                )}

                {manifest.situation === "pronto" && (
                    <p className="poph-mono-muted" style={{ margin: 0 }}>
                        {t("integrations.secretsBlankNote")}
                    </p>
                )}
            </form>
        </SofaModal>
    );
}
