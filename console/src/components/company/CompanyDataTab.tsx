import { useEffect, useMemo, useState } from "react";
import {
    IconCopy,
    IconRefresh,
    IconTrash,
    SofaBanner,
    SofaButton,
    SofaConfirmDialog,
    SofaField,
    SofaInput,
    SofaSelect,
    SofaSwitch,
    SofaTextarea,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import type { Org } from "../../api/client";
import { useAffordance } from "../../assistant";
import {
    deleteOrg,
    getOrg,
    retentionDays,
    updateOrg,
    versionConflict,
    type OrgChange,
} from "../../api/orgs";
import { useI18n } from "../../i18n";
import { IconArchive } from "../shell/icons";
import { DialogExclusion } from "../DialogExclusion";
import {
    chosenRetention,
    companyConfig,
    companyDescription,
    retentionChoice,
    statusLabelKey,
    type RetentionChoice,
} from "./companyData";

const NAME_LIMIT = 120;

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

export type CompanyDataTabProps = {
    org: Org;
    advanced: boolean;
    readOnly?: boolean;
    onSaved: (org: Org) => void;
    onDeleted: () => void;
};

export function CompanyDataTab({
    org,
    advanced,
    readOnly = false,
    onSaved,
    onDeleted,
}: CompanyDataTabProps) {
    const { translate: t, formatDateTime } = useI18n();

    const [name, setName] = useState(org.name);
    const [description, setDescription] = useState(companyDescription(org.config));
    const [active, setActive] = useState(org.status === "active");
    const [choice, setChoice] = useState<RetentionChoice>(
        () => retentionChoice(retentionDays(org)).choice,
    );
    const [custom, setCustom] = useState(
        () => retentionChoice(retentionDays(org)).custom,
    );
    const [version, setVersion] = useState(org.version);
    const [errorName, setErrorName] = useState<string | undefined>(undefined);
    const [errorRetention, setErrorRetention] = useState<string | undefined>(undefined);
    const [general, setGeneral] = useState<string | null>(null);
    const [conflict, setConflict] = useState<string | null>(null);
    const [notice, setNotice] = useState<string | null>(null);
    const [busy, setBusy] = useState(false);
    const [confirmForever, setConfirmForever] = useState(false);
    const [confirmArchive, setConfirmArchive] = useState(false);
    const [confirmDelete, setConfirmDelete] = useState(false);

    useEffect(() => {
        setName(org.name);
        setDescription(companyDescription(org.config));
        setActive(org.status === "active");
        const saved = retentionChoice(retentionDays(org));
        setChoice(saved.choice);
        setCustom(saved.custom);
        setVersion(org.version);
    }, [org]);

    const archived = org.status === "archived";

    const days = useMemo(() => chosenRetention(choice, custom), [choice, custom]);

    const dirty =
        name !== org.name ||
        description !== companyDescription(org.config) ||
        (!archived && active !== (org.status === "active")) ||
        (days !== undefined && days !== retentionDays(org) && choice !== "default") ||
        (choice === "default" && retentionDays(org) !== undefined);

    function validate(): boolean {
        const foundName = name.trim() === "" ? t("company.nameRequired") : name.trim().length > NAME_LIMIT ? t("company.nameTooLong", { limit: NAME_LIMIT }) : undefined;
        const foundRetention =
            days === undefined ? t("company.retentionInvalid") : undefined;
        setErrorName(foundName);
        setErrorRetention(foundRetention);
        return foundName === undefined && foundRetention === undefined;
    }

    async function reload() {
        try {
            const fresh = await getOrg(org.id);
            setVersion(fresh.version);
            setConflict(null);
        } catch {
            setConflict(t("company.conflictBody"));
        }
    }

    async function save() {
        if (busy) return;
        setGeneral(null);
        setConflict(null);
        setNotice(null);
        if (!validate() || days === undefined) return;
        setBusy(true);
        try {
            const change: OrgChange = {
                name: name.trim(),
                config: companyConfig(org.config, description, days),
            };
            if (!archived) change.status = active ? "active" : "inactive";
            const saved = await updateOrg(org.id, version, change);
            onSaved(saved);
            setVersion(saved.version);
            setNotice(t("company.saved"));
            setConfirmForever(false);
        } catch (failure) {
            if (failure instanceof ApiError && failure.status === 412) {
                const versions = versionConflict(failure);
                if (versions?.current !== undefined) setVersion(versions.current);
                setConflict(
                    versions?.current === undefined
                        ? t("company.conflictBody")
                        : `${t("company.conflictBody")} v${versions.current}.`,
                );
                return;
            }
            setGeneral(
                failure instanceof ApiError ? failure.message : t("company.saveFailed"),
            );
        } finally {
            setBusy(false);
        }
    }

    function requestSave() {
        if (!validate() || days === undefined) return;
        const wasForever = retentionDays(org) === 0;
        if (days === 0 && !wasForever) {
            setConfirmForever(true);
            return;
        }
        void save();
    }

    async function setStatus(status: string, message: string) {
        try {
            const saved = await updateOrg(org.id, version, { status });
            onSaved(saved);
            setVersion(saved.version);
            setActive(status === "active");
            setNotice(message);
        } catch (failure) {
            setGeneral(
                failure instanceof ApiError ? failure.message : t("company.saveFailed"),
            );
        }
    }

    const copyId = async () => {
        try {
            if (navigator.clipboard?.writeText === undefined) throw new Error("clipboard");
            await navigator.clipboard.writeText(org.id);
            setNotice(t("company.copiedId"));
        } catch {
            setGeneral(t("company.copyFailed"));
        }
    };

    const retentionOptions: { value: RetentionChoice; label: string }[] = [
        { value: "default", label: t("company.retentionDefault") },
        { value: "30", label: t("company.retention30") },
        { value: "60", label: t("company.retention60") },
        { value: "90", label: t("company.retention90") },
        { value: "forever", label: t("company.retentionForever") },
        { value: "custom", label: t("company.retentionCustom") },
    ];

    useAffordance({
        id: "company.name",
        kind: "text",
        label: t("company.name"),
        value: name,
        enabled: !readOnly,
        onChange: (value) => setName(String(value)),
    });

    useAffordance({
        id: "company.description",
        kind: "text",
        label: t("company.descriptionLabel"),
        value: description,
        enabled: !readOnly,
        onChange: (value) => setDescription(String(value)),
    });

    useAffordance({
        id: "company.active",
        kind: "toggle",
        label: t("company.activeLabel"),
        value: active && !archived,
        visible: !archived,
        enabled: !readOnly,
        onChange: (value) => setActive(value === true || value === "true"),
    });

    useAffordance({
        id: "company.retention",
        kind: "select",
        label: t("company.retentionLabel"),
        value: choice,
        options: retentionOptions.map((option) => option.value),
        enabled: !readOnly,
        onChange: (value) => setChoice(String(value) as RetentionChoice),
    });

    useAffordance({
        id: "company.retention_days",
        kind: "number",
        label: t("company.retentionDaysLabel"),
        value: custom,
        visible: choice === "custom",
        enabled: !readOnly,
        onChange: (value) => setCustom(String(value)),
    });

    useAffordance({
        id: "company.discard",
        kind: "button",
        label: t("company.discard"),
        visible: !readOnly,
        enabled: dirty && !busy,
        onClick: () => {
            setName(org.name);
            setDescription(companyDescription(org.config));
            setActive(org.status === "active");
            const saved = retentionChoice(retentionDays(org));
            setChoice(saved.choice);
            setCustom(saved.custom);
        },
    });

    useAffordance({
        id: "company.save",
        kind: "commit",
        label: t("company.save"),
        summary: t("company.saved"),
        visible: !readOnly,
        enabled: dirty && !busy,
        dirty,
        commit: { risk: "R1", destructive: false },
    });

    useAffordance({
        id: "company.archive",
        kind: "button",
        label: t("company.archive"),
        visible: !readOnly && !archived,
        onClick: () => setConfirmArchive(true),
    });

    useAffordance({
        id: "company.reactivate",
        kind: "button",
        label: t("company.reactivate"),
        visible: !readOnly && archived,
        onClick: () => void setStatus("active", t("company.unarchived")),
    });

    useAffordance({
        id: "company.delete",
        kind: "commit",
        label: t("company.delete"),
        summary: t("company.deleteConfirm"),
        visible: !readOnly,
        commit: { risk: "R3", destructive: true },
    });

    useAffordance({
        id: "company.copy_id",
        kind: "button",
        label: t("company.copyId"),
        visible: advanced,
        onClick: () => void copyId(),
    });

    return (
        <div className="poph-co-stack">
            {notice !== null && (
                <SofaBanner
                    tone="success"
                    className="poph-co-notice"
                    title={notice}
                    dismissLabel={t("company.dismiss")}
                    onDismiss={() => setNotice(null)}
                />
            )}
            {archived && (
                <SofaBanner
                    tone="warn"
                    className="poph-co-notice"
                    title={t("company.archivedBannerTitle")}
                    action={
                        readOnly ? undefined : (
                            <SofaButton
                                variant="secondary"
                                size="sm"
                                onClick={() => void setStatus("active", t("company.unarchived"))}
                            >
                                {t("company.reactivate")}
                            </SofaButton>
                        )
                    }
                >
                    {t("company.archivedBannerBody")}
                </SofaBanner>
            )}
            {conflict !== null && (
                <SofaBanner
                    tone="warn"
                    className="poph-co-notice"
                    title={t("company.conflictTitle")}
                    action={
                        <SofaButton variant="secondary" size="sm" onClick={() => void reload()}>
                            {t("company.reload")}
                        </SofaButton>
                    }
                >
                    {conflict}
                </SofaBanner>
            )}
            {general !== null && (
                <SofaBanner tone="danger" className="poph-co-notice" title={t("company.saveFailed")}>
                    {general}
                </SofaBanner>
            )}

            <section className="poph-co-panel" aria-labelledby="poph-co-identidade">
                <div className="poph-co-panel__head">
                    <h2 id="poph-co-identidade" className="poph-co-panel__title">
                        {t("company.sectionIdentity")}
                    </h2>
                </div>
                <div className="poph-co-form">
                    <SofaField
                        label={t("company.name")}
                        hint={t("company.nameHint")}
                        error={errorName}
                        required
                        htmlFor="poph-co-nome"
                    >
                        {(control) => (
                            <SofaInput
                                {...withoutDescribedBy(control)}
                                value={name}
                                disabled={readOnly}
                                autoComplete="off"
                                onChange={(event) => setName(event.target.value)}
                            />
                        )}
                    </SofaField>
                    <SofaField
                        label={t("company.descriptionLabel")}
                        hint={t("company.descriptionHint")}
                        htmlFor="poph-co-descricao"
                    >
                        {(control) => (
                            <SofaTextarea
                                {...withoutDescribedBy(control)}
                                rows={3}
                                value={description}
                                disabled={readOnly}
                                onChange={(event) => setDescription(event.target.value)}
                            />
                        )}
                    </SofaField>
                </div>
            </section>

            <section className="poph-co-panel" aria-labelledby="poph-co-situacao">
                <div className="poph-co-panel__head">
                    <h2 id="poph-co-situacao" className="poph-co-panel__title">
                        {t("company.sectionStatus")}
                    </h2>
                </div>
                <SofaSwitch
                    label={t("company.activeLabel")}
                    description={t("company.activeHint")}
                    checked={active && !archived}
                    disabled={archived || readOnly}
                    onChange={(event) => setActive(event.target.checked)}
                />
            </section>

            <section className="poph-co-panel" aria-labelledby="poph-co-retencao">
                <div className="poph-co-panel__head">
                    <h2 id="poph-co-retencao" className="poph-co-panel__title">
                        {t("company.sectionRetention")}
                    </h2>
                </div>
                <div className="poph-co-form poph-co-form--retention">
                    <SofaField
                        label={t("company.retentionLabel")}
                        hint={t("company.retentionHint")}
                        htmlFor="poph-co-retencao-escolha"
                    >
                        {(control) => (
                            <SofaSelect
                                {...withoutDescribedBy(control)}
                                value={choice}
                                disabled={readOnly}
                                onChange={(event) =>
                                    setChoice(event.target.value as RetentionChoice)
                                }
                            >
                                {retentionOptions.map((option) => (
                                    <option key={option.value} value={option.value}>
                                        {option.label}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>
                    {choice === "custom" && (
                        <SofaField
                            label={t("company.retentionDaysLabel")}
                            hint={t("company.retentionDaysHint")}
                            error={errorRetention}
                            htmlFor="poph-co-retencao-dias"
                        >
                            {(control) => (
                                <SofaInput
                                    {...withoutDescribedBy(control)}
                                    inputMode="numeric"
                                    value={custom}
                                    disabled={readOnly}
                                    onChange={(event) => setCustom(event.target.value)}
                                />
                            )}
                        </SofaField>
                    )}
                    {advanced && retentionDays(org) !== undefined && (
                        <p className="poph-co-muted">
                            {t("company.technicalRetention")}: {retentionDays(org)}
                        </p>
                    )}
                </div>
            </section>

            {advanced && (
                <section className="poph-co-panel" aria-labelledby="poph-co-tecnico">
                    <div className="poph-co-panel__head">
                        <h2 id="poph-co-tecnico" className="poph-co-panel__title">
                            {t("company.technicalTitle")}
                        </h2>
                        <SofaButton
                            variant="secondary"
                            size="sm"
                            icon={<IconCopy size={14} aria-hidden="true" />}
                            onClick={() => void copyId()}
                        >
                            {t("company.copyId")}
                        </SofaButton>
                    </div>
                    <dl className="poph-co-ids">
                        <div>
                            <dt>{t("company.technicalSlug")}</dt>
                            <dd>{org.slug}</dd>
                        </div>
                        <div>
                            <dt>{t("company.technicalId")}</dt>
                            <dd>{org.id}</dd>
                        </div>
                        <div>
                            <dt>{t("company.technicalVersion")}</dt>
                            <dd>v{version}</dd>
                        </div>
                        <div>
                            <dt>{t("company.technicalStatus")}</dt>
                            <dd>{t(statusLabelKey(org.status))}</dd>
                        </div>
                        <div>
                            <dt>{t("company.technicalCreated")}</dt>
                            <dd>{formatDateTime(org.created_at)}</dd>
                        </div>
                        <div>
                            <dt>{t("company.technicalUpdated")}</dt>
                            <dd>{formatDateTime(org.updated_at)}</dd>
                        </div>
                        {org["instance"] !== undefined && org["instance"] !== null && (
                            <div>
                                <dt>{t("company.technicalInstance")}</dt>
                                <dd>{org["instance"]}</dd>
                            </div>
                        )}
                    </dl>
                </section>
            )}

            {!readOnly && (
                <div className="poph-co-savebar" role="group" aria-label={t("company.save")}>
                    <span className="poph-co-savebar__state">
                        {dirty ? "" : t("company.nothingToSave")}
                    </span>
                    <div className="poph-co-savebar__actions">
                        <SofaButton
                            variant="secondary"
                            disabled={!dirty || busy}
                            onClick={() => {
                                setName(org.name);
                                setDescription(companyDescription(org.config));
                                setActive(org.status === "active");
                                const saved = retentionChoice(retentionDays(org));
                                setChoice(saved.choice);
                                setCustom(saved.custom);
                            }}
                        >
                            {t("company.discard")}
                        </SofaButton>
                        <SofaButton
                            variant="primary"
                            loading={busy}
                            disabled={!dirty || busy}
                            onClick={requestSave}
                        >
                            {t("company.save")}
                        </SofaButton>
                    </div>
                </div>
            )}

            {!readOnly && (
                <section className="poph-co-risk" aria-labelledby="poph-co-risco">
                    <div className="poph-co-risk__texts">
                        <h2 id="poph-co-risco" className="poph-co-panel__title">
                            {t("company.riskTitle")}
                        </h2>
                        <p className="poph-co-muted">{t("company.riskBody")}</p>
                    </div>
                    <div className="poph-co-risk__actions">
                        {archived ? (
                            <SofaButton
                                variant="secondary"
                                icon={<IconRefresh size={14} aria-hidden="true" />}
                                onClick={() => void setStatus("active", t("company.unarchived"))}
                            >
                                {t("company.reactivate")}
                            </SofaButton>
                        ) : (
                            <SofaButton
                                variant="secondary"
                                icon={<IconArchive size={14} aria-hidden="true" />}
                                onClick={() => setConfirmArchive(true)}
                            >
                                {t("company.archive")}
                            </SofaButton>
                        )}
                        <SofaButton
                            variant="danger"
                            icon={<IconTrash size={14} aria-hidden="true" />}
                            onClick={() => setConfirmDelete(true)}
                        >
                            {t("company.delete")}
                        </SofaButton>
                    </div>
                </section>
            )}

            <SofaConfirmDialog
                open={confirmForever}
                onOpenChange={(open) => {
                    if (!open && !busy) setConfirmForever(false);
                }}
                title={t("company.retentionForeverTitle")}
                description={t("company.retentionForeverBody")}
                confirmLabel={t("company.retentionForeverAction")}
                cancelLabel={t("common.cancel")}
                closeLabel={t("common.cancel")}
                onConfirm={() => void save()}
                loading={busy}
            />

            <SofaConfirmDialog
                open={confirmArchive}
                onOpenChange={(open) => {
                    if (!open) setConfirmArchive(false);
                }}
                title={t("company.archiveTitle")}
                description={t("company.archiveBody", { name: org.name })}
                confirmLabel={t("company.archiveAction")}
                cancelLabel={t("common.cancel")}
                closeLabel={t("common.cancel")}
                tone="danger"
                onConfirm={() => {
                    setConfirmArchive(false);
                    void setStatus("archived", t("company.archived"));
                }}
            />

            <DialogExclusion
                opened={confirmDelete}
                onClose={() => setConfirmDelete(false)}
                title={t("company.deleteTitle")}
                description={t("company.deleteDescription", { name: org.name })}
                resource={org.name}
                labelResource={t("company.deleteResourceLabel")}
                labelConfirm={t("company.deleteConfirm")}
                consequencia={
                    <p className="poph-co-impact">{t("company.deleteConsequence")}</p>
                }
                allowForce
                forceOnlyAfterRefusal
                labelForce={t("company.deleteForceLabel")}
                descriptionForce={t("company.deleteForceHint")}
                onConfirm={async (force) => {
                    await deleteOrg(org.id, force);
                }}
                onDelete={onDeleted}
            />
        </div>
    );
}
